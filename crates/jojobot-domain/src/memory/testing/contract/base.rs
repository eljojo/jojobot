use super::support::{add, capture, edit, ensure, other_caller, state, state_patch};
use super::*;
use crate::memory::{
    CLAIMS_ROLE, DEFAULT_THOUGHT_BODY_CAP, READ_FROM, READ_REF, RULE_SEATS, Receipt,
    THOUGHT_BODY_CAP, THOUGHT_CAPACITY, thought_room,
};

/// Add an entity the guard is expected to **refuse first** — the way a
/// caller really gets one made: read the refusal, take the token it minted,
/// come again with it.
///
/// The token is read out of the answer rather than made up beside it. A
/// setup line that mints its own token proves nothing about the store it is
/// setting up, and would pass on one that accepts any string.
async fn add_over_the_screen<M: Memory>(store: &M, new: NewEntity) -> Entity {
    let id = new.id.clone();
    let Guarded::Blocked {
        attempted,
        candidates,
    } = store
        .add_entity(new.clone())
        .await
        .expect("add_entity should succeed")
    else {
        panic!("{id} was expected to hit the near-miss screen and did not");
    };
    store
        .add_entity(NewEntity {
            override_token: Some(guard::override_token(&attempted, &candidates)),
            // Asked for only where the refusal rests on the name alone, so a
            // refusal on the spelling is still lifted by the token it minted.
            override_reason: candidates
                .iter()
                .any(|m| m.reason.needs_a_reason())
                .then(|| "a different thing that shares the name".to_string()),
            ..new
        })
        .await
        .expect("add_entity should succeed")
        .written()
        .unwrap_or_else(|| panic!("the refusal's own token must let {id} through"))
}

/// Fetch the fact the store returned from `capture`, read back by id.
async fn read_back<M: Memory>(store: &M, subject: &EntityId, id: &FactId) -> Fact {
    store
        .recall(subject)
        .await
        .expect("recall should succeed")
        .into_iter()
        .find(|f| &f.id == id)
        .unwrap_or_else(|| panic!("recall must return the captured fact (id {id})"))
}

/// **The claim an address names, or nothing** — followed the ordinary way,
/// through a recall of the doc the address points into.
///
/// This is what "a pointer resolves" means to a caller: it has an address
/// and nothing else, so it goes to the home and looks for the id. **It
/// re-computes no part of the answer** — a case that worked out for itself
/// where a claim ought to have ended up would stay green over a store that
/// put it somewhere else.
async fn claim_at<M: Memory>(store: &M, address: &FactAddress) -> Option<Fact> {
    store
        .recall(&address.home)
        .await
        .ok()
        .and_then(|facts| facts.into_iter().find(|f| f.id == address.local))
}

/// **What the thing IS**, read the way the served answer reads it: one
/// dense row, folded, off the store rather than off records the caller
/// folded for itself.
pub(super) async fn thing_fields<M: Memory>(
    store: &M,
    id: &EntityId,
) -> std::collections::BTreeMap<String, String> {
    graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(id.clone()),
                ..graph::Selection::default()
            },
            include: graph::Include {
                facts: false,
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
    .first()
    .unwrap_or_else(|| panic!("a walk from {id} must answer with the thing itself"))
    .fields
    .clone()
}

/// One entity out of the store's own listing — the read path for entities.
async fn read_entity<M: Memory>(store: &M, id: &EntityId) -> Entity {
    store
        .list_entities(None)
        .await
        .expect("list_entities should succeed")
        .into_iter()
        .find(|e| &e.id == id)
        .unwrap_or_else(|| panic!("list_entities must return {id}"))
}

// --- facts (slice 1, still binding) --------------------------------------

/// The core invariant: a captured fact is returned by a later recall.
pub async fn capture_reads_back<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-readback");
    let captured = capture(
        store,
        NewFact::about(subject.clone(), "drinks oat milk", date(2026, 7, 24)),
    )
    .await;
    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(seen, captured, "recalled fact must be byte-identical");
}

/// **A `derived_from` names a claim, and the claim has to be there.**
///
/// The surface teaches that everything a write names must already exist,
/// and a claim is named as surely as an entity is. A field that takes any
/// well-formed address without looking makes a link to a claim that never
/// existed — a citation to nothing, and the reader it fails is a later
/// session following the provenance chain, which is the whole reason the
/// field is there.
///
/// Both halves, in one read. The refusal alone passes on a store whose
/// capture is simply broken; the acceptance alone passes on the store that
/// checked nothing.
pub async fn derived_from_must_name_a_fact_that_exists<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-derived");
    let source = capture(
        store,
        NewFact::about(subject.clone(), "said the ferry moved", date(2026, 4, 1)),
    )
    .await;

    // Named and there: accepted, and the link reads back off the record.
    let derived = capture(
        store,
        NewFact {
            derived_from: Some(source.address()),
            ..NewFact::about(
                subject.clone(),
                "so the crossing is longer now",
                date(2026, 4, 2),
            )
        },
    )
    .await;
    assert_eq!(
        read_back(store, &subject, &derived.id).await.derived_from,
        Some(source.address()),
        "a link to a claim that exists survives the write"
    );

    // Named and absent: refused, with the addresses that do exist.
    let missing = FactAddress::parse("person:contract-derived#f99").expect("well-formed");
    let refused = store
        .capture(NewFact {
            derived_from: Some(missing.clone()),
            ..NewFact::about(subject.clone(), "and the fare went up", date(2026, 4, 3))
        })
        .await;
    let Err(MemoryError::UnknownFact { attempted, nearest }) = &refused else {
        panic!("a derived_from naming no claim must be refused as a miss, got {refused:?}");
    };
    assert_eq!(attempted, &missing.to_string());
    assert!(
        nearest.contains(&source.address().to_string()),
        "the addresses that DO exist are what makes it repairable: {nearest:?}"
    );

    // A home nobody has heard of is an ENTITY miss, which is the shape
    // `retract` already answers with. Two shapes, no third: what is absent
    // differs, so what the caller does about it differs.
    let nowhere = FactAddress::parse("person:contract-nobody#f1").expect("well-formed");
    let refused = store
        .capture(NewFact {
            derived_from: Some(nowhere),
            ..NewFact::about(subject.clone(), "and the pier closed", date(2026, 4, 4))
        })
        .await;
    assert!(
        matches!(refused, Err(MemoryError::UnknownEntity { .. })),
        "a derived_from whose home is unknown is an entity miss, got {refused:?}"
    );

    // Nothing was written by either refusal. A guard that refuses and
    // writes anyway is the failure this whole rule exists to prevent
    // (rule 18).
    let facts = store.recall(&subject).await.expect("recall should succeed");
    assert_eq!(
        facts.len(),
        2,
        "a refused capture leaves the record as it was: {facts:?}"
    );
}

/// **The same rule, reached by an EDIT.** The case above proves it at
/// capture; `update_fact`'s own check of `derived_from` is the sibling that
/// was never driven through this path, and it disagrees with itself in both
/// directions there: a near miss on the fact answers with no candidates at
/// all (screened against the raw handle rather than the storage key it
/// resolves to), and a totally unknown home is answered as a FACT miss
/// instead of an ENTITY miss — the one shape `stands_for`'s own edit-path
/// check, right beside this one, already gets right.
///
/// Both halves, in one read, exactly as the capture case above: the refusal
/// alone passes on an edit path that is simply broken; the candidates alone
/// pass on a store that refuses but reports nothing repairable.
pub async fn derived_from_on_an_edit_must_name_a_fact_that_exists<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-citation-editpath");
    let source = capture(
        store,
        NewFact::about(subject.clone(), "said the ferry moved", date(2026, 4, 1)),
    )
    .await;
    let target = capture(
        store,
        NewFact::about(
            subject.clone(),
            "so the crossing is longer now",
            date(2026, 4, 2),
        ),
    )
    .await;

    // Named and there: accepted, and the link reads back off the record.
    let edited = edit(
        store,
        &target.address(),
        FactPatch {
            derived_from: Some(source.address()),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        edited.derived_from,
        Some(source.address()),
        "a link to a claim that exists survives the edit"
    );

    // Named and absent, on a home that IS known: refused, with the
    // addresses that do exist.
    let missing = FactAddress::parse("person:contract-citation-editpath#f99").expect("well-formed");
    let refused = store
        .update_fact(
            &target.address(),
            FactPatch {
                derived_from: Some(missing.clone()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    let Err(MemoryError::UnknownFact { attempted, nearest }) = &refused else {
        panic!("an edit's derived_from naming no claim must be refused as a miss, got {refused:?}");
    };
    assert_eq!(attempted, &missing.to_string());
    assert!(
        nearest.contains(&source.address().to_string()),
        "the addresses that DO exist are what makes it repairable: {nearest:?}"
    );

    // A home nobody has heard of is an ENTITY miss.
    let nowhere = FactAddress::parse("person:contract-orphaned-editpath#f1").expect("well-formed");
    let refused = store
        .update_fact(
            &target.address(),
            FactPatch {
                derived_from: Some(nowhere),
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    assert!(
        matches!(refused, Err(MemoryError::UnknownEntity { .. })),
        "an edit's derived_from whose home is unknown is an entity miss, got {refused:?}"
    );

    // Nothing was written by either refusal.
    let after = read_back(store, &subject, &target.id).await;
    assert_eq!(
        after.derived_from,
        Some(source.address()),
        "a refused edit leaves the record exactly as the accepted one left it",
    );
}

/// Every field survives capture→recall unchanged and byte-identical —
/// `derived_from` included, since it is a fact field like any other and
/// this is the one test that pins ALL of them at once.
/// 🚨 **Told "over the summer", a claim records NO day, and that is the
/// whole point.**
///
/// One date column meant one slot and two meanings, so a writer with a
/// vague answer had to pick a day or lose the claim — and picking one puts
/// a date nobody stated on a record that may carry the operator's own word.
/// **Absent is a complete answer.**
///
/// ⛔️ **PAIRED, and the pair is what makes it a split rather than a
/// dropped column:** a claim told an actual day still records it, and the
/// claim's own date is untouched in both. **Without the second half this
/// passes against a store that silently discards every event date.**
pub async fn a_claim_can_say_nothing_about_when_the_thing_happened<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-summertime");
    ensure(store, &subject).await;

    let vague = capture(
        store,
        NewFact::about(subject.clone(), "brought the pump back", date(2026, 10, 11)),
    )
    .await;
    assert_eq!(
        vague.happened_at, None,
        "a claim nobody gave a day for invented one",
    );
    assert_eq!(
        vague.recorded_at,
        date(2026, 10, 11),
        "the claim's own date moved when the other one was left off",
    );

    let dated = capture(
        store,
        NewFact {
            happened_at: Some(date(2026, 6, 14)),
            ..NewFact::about(subject.clone(), "came to the survey", date(2026, 10, 11))
        },
    )
    .await;
    assert_eq!(
        dated.happened_at,
        Some(date(2026, 6, 14)),
        "a day the caller was actually given was dropped",
    );
    assert_eq!(dated.recorded_at, date(2026, 10, 11));

    // Both survive the journey back out of the store, which is the only
    // thing that says the column exists rather than the value being echoed.
    assert_eq!(read_back(store, &subject, &vague.id).await, vague);
    assert_eq!(read_back(store, &subject, &dated.id).await, dated);
}

/// **A claim's span covers every day it ran, and a single day still covers
/// only itself.**
///
/// ⛔️ **PAIRED, for the same reason [`a_claim_can_say_nothing_about_when_the_thing_happened`]
/// is:** a span read back wrong would pass this on its own if nothing also
/// proved the ordinary single-day shape is untouched by the column beside it.
/// Without the single-day half, a store that always answered `true` — or
/// that dropped `happened_at` down to the day range 101 started reading —
/// would still look correct here.
pub async fn a_claims_span_covers_every_day_it_ran<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-spanned");
    ensure(store, &subject).await;

    let festival = capture(
        store,
        NewFact {
            happened_at: Some(date(2026, 4, 18)),
            happened_through: Some(date(2026, 4, 20)),
            ..NewFact::about(subject.clone(), "ran the whole weekend", date(2026, 4, 22))
        },
    )
    .await;
    assert_eq!(festival.happened_at, Some(date(2026, 4, 18)));
    assert_eq!(
        festival.happened_through,
        Some(date(2026, 4, 20)),
        "the far end of the span was dropped",
    );
    assert_eq!(
        read_back(store, &subject, &festival.id).await,
        festival,
        "the span did not survive the journey back out of the store",
    );

    // The positive: every day from the start through the end.
    for day in [date(2026, 4, 18), date(2026, 4, 19), date(2026, 4, 20)] {
        assert!(
            festival.happened_covers(day),
            "{day} is inside the span and must be covered",
        );
    }
    // The negative: a window that misses the span entirely must not find it —
    // the day before it opened and the day after it closed.
    for day in [date(2026, 4, 17), date(2026, 4, 21)] {
        assert!(
            !festival.happened_covers(day),
            "{day} is outside the span and must not be covered",
        );
    }

    // **Unchanged**: a single-day claim, no far end at all, covers only that
    // one day — before this column existed and after, the same answer.
    let errand = capture(
        store,
        NewFact {
            happened_at: Some(date(2026, 4, 18)),
            ..NewFact::about(subject.clone(), "picked up the badges", date(2026, 4, 22))
        },
    )
    .await;
    assert_eq!(
        errand.happened_through, None,
        "an ordinary single-day claim must not grow a far end nobody gave it",
    );
    assert_eq!(
        read_back(store, &subject, &errand.id).await,
        errand,
        "a single-day claim did not survive the journey back out of the store",
    );
    assert!(errand.happened_covers(date(2026, 4, 18)));
    for day in [date(2026, 4, 17), date(2026, 4, 19)] {
        assert!(
            !errand.happened_covers(day),
            "a single-day claim must not cover {day}",
        );
    }
}

/// **An end with no start names a span nobody can read, on a fresh claim.**
///
/// The same shape `ValueType::DateRange` was built to prevent for a
/// caller-declared key — a range with no start half is refused there too.
/// A NAMED field gets the same floor.
pub async fn happened_through_with_no_start_is_refused<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-openended");
    ensure(store, &subject).await;

    let err = store
        .capture(NewFact {
            happened_through: Some(date(2026, 4, 20)),
            ..NewFact::about(subject, "an end with no start", date(2026, 4, 22))
        })
        .await
        .expect_err("an end with no start must be refused rather than written");
    assert!(
        matches!(&err, MemoryError::InvalidFact(said) if said.contains("happened_at")),
        "the refusal must name the way forward: {err:?}",
    );
}

/// **The hard half: whether the record's OWN state, not just the patch, is
/// what a caller is held to.**
///
/// ⛔️ **PAIRED, and the positive is the one that matters most.** A strict fix
/// that refuses whenever the patch's own `happened_at` argument is absent
/// would break the ordinary case — learning a trip's end after its start was
/// already on file — which this proves succeeds. The negative proves the
/// other direction still catches what it must: clearing the start out from
/// under a standing end.
pub async fn a_patch_may_widen_a_standing_start_but_not_orphan_one<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-openended");
    ensure(store, &subject).await;

    let claim = capture(
        store,
        NewFact {
            happened_at: Some(date(2026, 4, 18)),
            ..NewFact::about(subject, "the trip started", date(2026, 4, 22))
        },
    )
    .await;
    let address = claim.address();

    // The case that matters most: an end alone, against a start already on
    // the record, is an ordinary edit and must succeed.
    let widened = store
        .update_fact(
            &address,
            FactPatch {
                happened_through: Some(date(2026, 4, 20)),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("a start already stands, so an end alone is a valid edit");
    assert_eq!(widened.happened_at, Some(date(2026, 4, 18)));
    assert_eq!(widened.happened_through, Some(date(2026, 4, 20)));

    // Taking the start off a claim that still carries an end would leave the
    // end orphaned — refused, not silently accepted.
    let err = store
        .update_fact(
            &address,
            FactPatch {
                clear_happened_at: true,
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("clearing the start out from under a standing end must be refused");
    assert!(
        matches!(&err, MemoryError::InvalidFact(said) if said.contains("happened_at")),
        "the refusal must name the way forward: {err:?}",
    );
}

/// **The day a thing happened is versioned with the rest of the claim.**
///
/// A claim is a projection over its writes and each write carries the whole
/// claim. **Without this column on the substrate, a claim that GAINED a day
/// in a later edit would read exactly like one that always had it** — and
/// taking a guessed day back would leave no trace at all, which is the
/// repair this split exists to make possible.
///
/// **Three writes and three readings**: silent, then dated, then silent
/// again. The middle one is what a chain of identical values could not
/// produce.
pub async fn the_day_a_thing_happened_is_versioned_like_the_rest_of_the_claim<M: Memory>(
    store: &M,
) {
    let subject = EntityId::person("person:contract-pumpback");
    ensure(store, &subject).await;

    let claim = capture(
        store,
        NewFact::about(subject.clone(), "brought the pump back", date(2026, 10, 11)),
    )
    .await;
    let address = claim.address();

    // Learned late: an ordinary edit, which is how a day usually arrives.
    store
        .update_fact(
            &address,
            FactPatch {
                happened_at: Some(date(2026, 8, 15)),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("the guard waves it through");

    // …and taken back off, because it turned out to be somebody's estimate.
    store
        .update_fact(
            &address,
            FactPatch {
                clear_happened_at: true,
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("the guard waves it through");

    let chain = store
        .claim_history(&address)
        .await
        .expect("the claim's history reads");
    let said: Vec<Option<Date>> = chain.iter().map(|w| w.happened_at).collect();
    assert_eq!(
        said,
        vec![None, Some(date(2026, 8, 15)), None],
        "the substrate did not keep what each write said about the day",
    );

    // The claim as it stands says nothing, which is what the last write
    // said — so the projection and the chain agree.
    let now = read_back(store, &subject, &claim.id).await;
    assert_eq!(now.happened_at, None);
}

pub async fn preserves_all_fields<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-fields");
    // A claim that is really there: `derived_from` names one, and naming
    // one that does not exist is refused rather than stored.
    let source = capture(
        store,
        NewFact::about(subject.clone(), "mentioned the café", date(2026, 3, 8)),
    )
    .await
    .address();
    assert_eq!(
        source.to_string(),
        "person:contract-fields#f1",
        "the first claim on an entity is addressed f1, and that address is what a link carries"
    );
    let new = NewFact {
        app_stamp: None,
        subject: subject.clone(),
        content: "prefers a café table".into(),
        details: Some("mentioned it twice".into()),
        provenance: Provenance::Testimony,
        standing: Some(Standing::Open),
        status: FactStatus::Active,
        recorded_at: date(2026, 3, 9),
        happened_at: Some(date(2026, 3, 7)),
        happened_through: Some(date(2026, 3, 8)),
        edge: None,
        fields: [("seats".to_string(), "2".to_string())]
            .into_iter()
            .collect(),
        refs: vec![subject.clone()],
        derived_from: Some(source.clone()),
        stale_after: None,
        receipt: None,
        drop: None,
        drop_because: None,
        borrow: false,
        aged_before: None,
        session: None,
        written_by_bot: None,
        sets: Default::default(),
        derived: Default::default(),
        also_written: Vec::new(),
        must_override: None,
        must_day: None,
    };
    let captured = capture(store, new).await;
    assert_eq!(captured.subject, subject);
    assert_eq!(captured.content, "prefers a café table");
    assert_eq!(captured.details.as_deref(), Some("mentioned it twice"));
    assert_eq!(captured.provenance, Provenance::Testimony);
    assert_eq!(captured.standing, Standing::Open);
    assert_eq!(captured.recorded_at, date(2026, 3, 9));
    // **The two dates are stored apart and neither takes the other's
    // value.** A store that kept one column would answer this with the
    // claim's own day and look correct until somebody read it.
    assert_eq!(captured.happened_at, Some(date(2026, 3, 7)));
    assert_eq!(captured.happened_through, Some(date(2026, 3, 8)));
    assert_eq!(captured.fields.get("seats").map(String::as_str), Some("2"));
    assert_eq!(captured.refs, vec![subject.clone()]);
    assert_eq!(captured.derived_from, Some(source));

    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(seen, captured);
}

/// A raw pipe in content survives the round-trip (it must be escaped in the
/// table, not split into extra cells) — byte-identical.
pub async fn pipe_in_content_round_trips<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-pipe");
    let captured = capture(
        store,
        NewFact {
            details: Some("noted a|b in the margin".into()),
            ..NewFact::about(
                subject.clone(),
                "reads a|b|c pipe notation",
                date(2026, 7, 24),
            )
        },
    )
    .await;
    assert_eq!(captured.content, "reads a|b|c pipe notation");
    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(seen, captured);
}

/// A backslash in content or details survives the round-trip — byte-identical.
///
/// A contract case rather than a codec unit test, because it is a claim
/// about STORAGE: a fake keeping bytes verbatim answers yes whatever the
/// codec does, and only the real store can say the escape holds.
pub async fn a_backslash_in_content_round_trips<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-backslash");
    let captured = capture(
        store,
        NewFact {
            details: Some(r#"quoted it as \"exactly this\""#.into()),
            ..NewFact::about(
                subject.clone(),
                r"the path is c:\dir\file and a trailing \",
                date(2026, 7, 24),
            )
        },
    )
    .await;
    assert_eq!(
        captured.content,
        r"the path is c:\dir\file and a trailing \"
    );
    assert_eq!(
        captured.details.as_deref(),
        Some(r#"quoted it as \"exactly this\""#)
    );
    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(seen, captured);
}

/// **Details hold paragraph breaks, and every one of them survives storage.**
///
/// A contract case rather than a validation unit test, because it is a claim
/// about STORAGE: a fake keeping bytes verbatim answers yes whatever the real
/// store does to a line break. Three paragraphs, a blank line between each,
/// one indented line and a Windows break — the shapes a writer's prose
/// carries — captured, read back, then corrected to a different set of
/// paragraphs and read back again. The chain keeps what each write said.
pub async fn details_hold_paragraph_breaks_and_round_trip<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-paragraphs");
    let first =
        "Why the rule exists.\n\nWhat it forbids.\n    an indented line\n\nWhat to do instead.";
    let captured = capture(
        store,
        NewFact {
            details: Some(first.into()),
            ..NewFact::about(
                subject.clone(),
                "keeps its reasoning in paragraphs",
                date(2026, 10, 7),
            )
        },
    )
    .await;
    assert_eq!(captured.details.as_deref(), Some(first));
    assert_eq!(captured.content, "keeps its reasoning in paragraphs");
    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(
        seen.details.as_deref(),
        Some(first),
        "every break survives the store"
    );

    let second = "Edited.\r\n\r\nA windows break above, and a trailing break below.\n";
    let edited = edit(
        store,
        &captured.address(),
        FactPatch {
            details: Some(second.into()),
            ..Default::default()
        },
    )
    .await;
    // Edge whitespace is not significant (see `normalize_details`); what is
    // between the first and last character is the writer's.
    let stored = second.trim();
    assert_eq!(edited.details.as_deref(), Some(stored));
    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(seen.details.as_deref(), Some(stored));

    let chain = store
        .claim_history(&captured.address())
        .await
        .expect("the claim's history reads");
    let said: Vec<Option<&str>> = chain.iter().map(|w| w.details.as_deref()).collect();
    assert_eq!(
        said,
        vec![Some(first), Some(stored)],
        "the substrate keeps the breaks each write carried"
    );

    // The claim above them is still one line.
    let refused = store
        .capture(NewFact::about(
            subject.clone(),
            "a headline\nin two lines",
            date(2026, 10, 7),
        ))
        .await;
    assert!(
        matches!(refused, Err(MemoryError::InvalidFact(_))),
        "content stays one line, got {refused:?}"
    );
}

/// Both provenance values survive independently — the regression guard for
/// the collision that dropped/corrupted facts when provenance was folded
/// into content. Testimony must come back testimony, inference inference.
pub async fn both_provenances_survive<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-provenance");
    let testi = capture(
        store,
        NewFact {
            provenance: Provenance::Testimony,
            ..NewFact::about(subject.clone(), "speaks two languages", date(2026, 1, 1))
        },
    )
    .await;
    let infer = capture(
        store,
        NewFact {
            // Content that ends in the human ❓ glyph must NOT be read as
            // inference-by-marker — provenance is its own column now.
            provenance: Provenance::Inference,
            ..NewFact::about(
                subject.clone(),
                "might prefer mornings ❓",
                date(2026, 1, 2),
            )
        },
    )
    .await;

    let seen_testi = read_back(store, &subject, &testi.id).await;
    let seen_infer = read_back(store, &subject, &infer.id).await;
    assert_eq!(seen_testi.provenance, Provenance::Testimony);
    assert_eq!(seen_testi.content, "speaks two languages");
    assert_eq!(seen_infer.provenance, Provenance::Inference);
    assert_eq!(seen_infer.content, "might prefer mornings ❓");
}

/// Edge whitespace is not significant: capture normalizes it, and the
/// returned fact is byte-identical to what recall reads back.
pub async fn edge_whitespace_is_normalized<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-whitespace");
    let captured = capture(
        store,
        NewFact::about(subject.clone(), "   likes espresso   ", date(2026, 7, 24)),
    )
    .await;
    assert_eq!(
        captured.content, "likes espresso",
        "capture must normalize edge whitespace"
    );
    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(seen, captured, "recalled fact must be byte-identical");
}

/// Two distinct captures are both recallable, each under its own id.
pub async fn multiple_facts_all_recallable<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-multi");
    let a = capture(
        store,
        NewFact::about(subject.clone(), "plays go", date(2026, 7, 1)),
    )
    .await;
    let b = capture(
        store,
        NewFact::about(subject.clone(), "learning Rust", date(2026, 7, 2)),
    )
    .await;
    assert_ne!(a.id, b.id, "each fact must get its own id");
    assert_eq!(read_back(store, &subject, &a.id).await.content, "plays go");
    assert_eq!(
        read_back(store, &subject, &b.id).await.content,
        "learning Rust"
    );
}

/// TEMPORARY(9.3.6) kept witness: Write-summary witness (consumers: search index refresh, observe).
/// **A store with no entity write and no claim write still answers its write
/// summary, naming no latest moment, and the summary moves when a claim is
/// written.**
///
/// The summary reads an aggregate over each log, and a store is free to answer
/// an aggregate over a table with no row in it with no row at all. **That reads
/// as an error to a caller that expects one row**, and the first read of a new
/// store is the one a refresh makes. **It has to run before any case writes**,
/// so the contract lists it first.
///
/// **The count is not pinned to zero here**: a layer that answers from memory
/// counts the times its image changed, which is one after it is filled. A store
/// whose summary counts its write log pins zero where it is built. **Paired in
/// the same case with a write**: no moment above is only worth something beside
/// a count that moves.
pub async fn the_write_summary_of_a_store_with_no_writes_answers_and_names_no_moment<M: Memory>(
    store: &M,
) {
    let Some(empty) = store
        .write_summary()
        .await
        .expect("a store with nothing written answers its summary")
    else {
        // A store that offers no cheap signal has nothing to say here.
        return;
    };
    assert_eq!(
        empty.entities.1, None,
        "a store that wrote no entity names no moment: {empty:?}"
    );
    assert_eq!(
        empty.facts.1, None,
        "a store that wrote no claim names no moment: {empty:?}"
    );

    capture(
        store,
        NewFact::about(
            EntityId::person("person:contract-summary"),
            "the summary moves",
            date(2026, 7, 1),
        ),
    )
    .await;
    let written = store
        .write_summary()
        .await
        .expect("the summary reads after a write")
        .expect("a store that offered the signal still does");
    assert!(
        written.facts.0 > empty.facts.0,
        "a claim was written and the summary counts no more than before: {empty:?} then {written:?}"
    );
}

/// Facts about one entity never leak into another's recall — each subject's
/// facts are isolated (a per-entity doc, in the real adapter).
pub async fn subjects_are_isolated<M: Memory>(store: &M) {
    let solo = EntityId::person("person:contract-solo");
    let duet = EntityId::person("person:contract-duet");
    capture(
        store,
        NewFact::about(solo.clone(), "solo fact", date(2026, 7, 1)),
    )
    .await;
    capture(
        store,
        NewFact::about(duet.clone(), "duet fact", date(2026, 7, 1)),
    )
    .await;

    let solo_facts = store.recall(&solo).await.expect("recall solo");
    assert!(
        solo_facts.iter().all(|f| f.subject == solo),
        "recall(solo) must only return solo's facts"
    );
    assert!(solo_facts.iter().any(|f| f.content == "solo fact"));
    assert!(
        !solo_facts.iter().any(|f| f.content == "duet fact"),
        "duet's fact must not appear under solo"
    );
}

/// An adversarial subject id — one carrying a pipe, a newline, a markdown
/// header, or a fence — is rejected at capture, never written. This is the
/// injection guard: a forged subject must not be able to fabricate a fact
/// row, a table, or a header in someone's doc.
pub async fn malicious_subjects_are_rejected<M: Memory>(store: &M) {
    for bad in [
        "person:contract-a|b",
        "person:contract-a\nb",
        "person:contract-a\n### forged",
        "person:contract-a`b`",
        "person:contract-a b",
        "receipt:not-a-kind",
    ] {
        let err = store
            .capture(NewFact::about(
                EntityId(bad.into()),
                "should never be stored",
                date(2026, 7, 24),
            ))
            .await
            .expect_err("a malicious subject must be rejected");
        assert!(
            matches!(err, MemoryError::InvalidSubject(_)),
            "expected InvalidSubject for {bad:?}, got {err:?}"
        );
    }
}

/// Recalling an entity nobody ever created is a MISS — `UnknownEntity`,
/// naming the attempt with the near candidates that explain it — never an
/// empty success. An empty page and a nonexistent entity are different
/// facts, and the production smoke test caught them dressed identically: a
/// caller told a bad handle "reads fine, no facts" can never repair it.
/// An entity that EXISTS with no facts still recalls empty, and nothing is
/// created either way.
pub async fn recall_unknown_is_a_miss_not_an_empty_page<M: Memory>(store: &M) {
    let never = EntityId::person("person:contract-never-captured");
    let err = store
        .recall(&never)
        .await
        .expect_err("an unknown entity must not read as an empty page");
    match &err {
        MemoryError::UnknownEntity { attempted, .. } => {
            assert_eq!(attempted, &never.to_string());
        }
        other => panic!("expected UnknownEntity, got {other:?}"),
    }

    // A typo'd handle explains itself: the miss carries its neighbour.
    let real = EntityId::person("person:contract-orient");
    ensure(store, &real).await;
    let typo = EntityId::person("person:contract-orjent");
    let err = store
        .recall(&typo)
        .await
        .expect_err("a typo'd handle is a miss");
    match &err {
        MemoryError::UnknownEntity { nearest, .. } => {
            assert!(
                nearest.iter().any(|m| m.handle == real),
                "the near candidate must surface: {err:?}"
            );
        }
        other => panic!("expected UnknownEntity, got {other:?}"),
    }

    // Exists-but-empty is the OTHER case, and it still reads fine.
    let facts = store
        .recall(&real)
        .await
        .expect("an existing entity's empty page reads");
    assert!(
        facts.is_empty(),
        "no facts were created along the way: {facts:?}"
    );
}

// --- the entity model ----------------------------------------------------

/// A fact can be about any kind that memory owns, not just people — and
/// each lands in its own home, addressable under its own handle.
///
/// ⛔️ **`session` is the exception, and it is a real one rather than a gap
/// in this case.** A session is addressable so a bot can ask the graph
/// about its own past runs, and it is written through the session verbs
/// alone: its life is a state machine — bound to its bot, wrapped once and
/// never reopened, only an abandoned run walking back — that a memory write
/// would step straight past. **Selectable is not writable, and this kind is
/// where those two part company.** A week of `usage` is the other: computed at
/// the read, so there is nothing to hold a fact.
pub async fn every_kind_holds_facts<M: Memory>(store: &M) {
    for kind in EntityKind::ALL
        .into_iter()
        .filter(|kind| !kind.is_projected())
    {
        let subject = EntityId::new(kind, format!("contract-kind-{kind}"));
        let captured = capture(
            store,
            NewFact::about(subject.clone(), format!("a {kind} fact"), date(2026, 7, 24)),
        )
        .await;
        assert_eq!(captured.subject.kind(), Some(kind));
        let seen = read_back(store, &subject, &captured.id).await;
        assert_eq!(seen.content, format!("a {kind} fact"));
    }
}

/// `add_entity` writes an entity of any kind, and the read path returns it
/// with every frontmatter field intact.
pub async fn add_entity_reads_back<M: Memory>(store: &M) {
    let id = EntityId("project:contract-atlas".into());
    let added = add(
        store,
        NewEntity {
            crm: Some("card:874".into()),
            boot: Boot::Always,
            ..NewEntity::new(id.clone(), "Atlas", "user-named")
        },
    )
    .await;
    assert_eq!(added.kind, EntityKind::PROJECT);

    let seen = read_entity(store, &id).await;
    assert_eq!(seen, added, "the listed entity must be byte-identical");
    assert_eq!(seen.name, "Atlas");
    assert_eq!(seen.source, "user-named");
    assert_eq!(seen.crm.as_deref(), Some("card:874"));
    assert_eq!(seen.boot, Boot::Always);
}

// --- the tree ------------------------------------------------------------

/// **An entity can name a parent, and it survives the read path.** A root
/// names none, which is what most entities are.
/// **Who points here, read from the far end.**
///
/// A reference key makes a value a link, and a store has to answer that
/// link from the thing it points AT — otherwise the only way to find the
/// records naming something is to read every record there is.
///
/// Every store answers the same three ways: a record naming the handle
/// comes back whatever key it used, a record naming something else does
/// not, and a key that was overwritten stops pointing. **The third is what
/// separates reading the writes from reading the records**: the write row
/// that named the old target is still in the store, and the record no
/// longer carries it.
/// **The two clocks, and they are allowed to disagree.**
///
/// A claim's date says when it is TRUE OF. The stamp says when this store
/// took it in. Neither is checked against the other, because both
/// disagreements are ordinary: a booking is true of a day that has not
/// arrived, and a backfill carries years of records that are true of days
/// long past and land this morning.
///
/// **The store writes the stamp.** Nothing above it can, which is what
/// makes *jojobot knew this then* something nobody can claim after the
/// fact.
pub async fn a_claim_carries_when_it_was_taken_in<M: Memory>(store: &M) {
    let subject = EntityId("person:contract-clocks".into());
    add(
        store,
        NewEntity::new(subject.clone(), "Contract Clocks", "contract-fixture"),
    )
    .await;

    let before = jiff::Timestamp::now();
    // True of a day long past, taken in now: the backfill.
    let backfilled = capture(
        store,
        NewFact::about(subject.clone(), "moved here", date(2022, 3, 1)),
    )
    .await;
    // True of a day that has not arrived, taken in now: the booking.
    let booked = capture(
        store,
        NewFact::about(subject.clone(), "flies out", date(2027, 6, 12)),
    )
    .await;
    let after = jiff::Timestamp::now();

    for (what, fact, held) in [
        ("the backfilled claim", &backfilled, date(2022, 3, 1)),
        ("the booking", &booked, date(2027, 6, 12)),
    ] {
        assert_eq!(fact.recorded_at, held, "{what} lost the day it is true of");
        let stamp = fact
            .inserted_at
            .unwrap_or_else(|| panic!("{what} came back with no stamp: {fact:?}"));
        assert!(
            before <= stamp && stamp <= after,
            "{what} was stamped outside the call that wrote it: {stamp}",
        );
    }

    // **Read back, because a stamp the write invented and the store did not
    // keep is not a stamp.**
    let held = store
        .recall(&subject)
        .await
        .expect("the claims read back")
        .into_iter()
        .map(|fact| (fact.content, fact.recorded_at, fact.inserted_at))
        .collect::<Vec<_>>();
    assert_eq!(
        held,
        vec![
            (
                "moved here".to_string(),
                date(2022, 3, 1),
                backfilled.inserted_at
            ),
            (
                "flies out".to_string(),
                date(2027, 6, 12),
                booked.inserted_at
            ),
        ],
        "a read gives back both clocks, unchanged",
    );

    // **An edit does not re-stamp.** Correcting a claim's wording is not
    // the moment this store learned it.
    let edited = edit(
        store,
        &backfilled.address(),
        FactPatch {
            content: Some("moved here in the spring".to_string()),
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        edited.inserted_at, backfilled.inserted_at,
        "an edit re-stamped the record with the moment somebody corrected it",
    );

    // **The day somebody set to look again survives storage**, and comes
    // off when an edit says so. It is the caller's judgement, unlike the
    // stamp above, so a caller may move it and remove it.
    let watched = capture(
        store,
        NewFact {
            stale_after: Some(date(2026, 12, 1)),
            ..NewFact::about(
                subject.clone(),
                "the rate is fixed for now",
                date(2026, 8, 1),
            )
        },
    )
    .await;
    assert_eq!(watched.stale_after, Some(date(2026, 12, 1)));
    assert_eq!(
        read_back(store, &subject, &watched.id).await.stale_after,
        Some(date(2026, 12, 1)),
        "the day did not survive the store",
    );
    let cleared = edit(
        store,
        &watched.address(),
        FactPatch {
            clear_stale_after: true,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        cleared.stale_after, None,
        "a claim nobody has to look at again still carries a day",
    );

    // **A retraction is a record in its own right**, so it is taken in at
    // the moment it is written — and the record it takes back keeps the
    // moment IT was taken in, because a retraction says a claim should not
    // have been recorded, never that it arrived later than it did.
    let taken_back = store
        .retract(
            &watched.address(),
            Some("written in error"),
            date(2026, 8, 2),
            &other_caller(),
            None,
        )
        .await
        .expect("the retraction lands");
    assert!(
        taken_back.record.inserted_at.is_some(),
        "the account of a retraction carries no stamp: {:?}",
        taken_back.record,
    );
    assert_eq!(
        taken_back.retracted.inserted_at, watched.inserted_at,
        "taking a claim back re-stamped it with the moment somebody took it back",
    );
}

/// **Lineage, walked from the source's end.**
///
/// A claim names what it was worked out from; this is the question nobody
/// could ask — **what was built on this** — and it is asked the moment a
/// claim is taken back.
///
/// Three legs, and the second two are what make the first mean anything: a
/// claim derived from this one is found · a claim about the same subject
/// that was derived from nothing is NOT found there · and **a claim that
/// stops resting on it stops being found**, which no test that only adds
/// records can catch.
/// **A folded value says which claim it came from and who backs it.**
///
/// The same string arrives whether the user said it this morning or an
/// assistant guessed it two years ago, and a reader that cannot tell them
/// apart has to treat both alike. **Under the default fold exactly one
/// write wins**, so the honest answer is that claim's own certainty.
///
/// Three legs. The winning write's certainty is reported · the loser's is
/// NOT, which is what stops this passing on a build that reports whatever
/// it finds first · and **the answer changes when the winning write
/// changes**, which no test that only adds one claim can reach.
/// **A claim an agent read out of a system of record, and what it costs to
/// say so.**
///
/// It is neither the user's word nor a guess: filing a statement as a
/// derivation makes a system of record read as a hypothesis, and filing it
/// as testimony puts words in somebody's mouth. **What makes it usable a
/// year later is the attribution**, so the claim is refused when it names
/// no system — the check is on the source and never on the standing.
///
/// Four legs, and each of the last three is why the first means anything:
/// unattributed is refused · attributed lands and **reads back settled**,
/// which is the whole point of the value · an ordinary derivation with no
/// source is untouched, so the rule reaches only the claims it is about ·
/// and **a claim that stops being machine-read stops being held to it**.
pub async fn a_machine_read_claim_names_what_it_was_read_from<M: Memory>(store: &M) {
    let subject = EntityId("person:contract-observed".into());
    add(
        store,
        NewEntity::new(subject.clone(), "Contract Observed", "contract-fixture"),
    )
    .await;

    let unattributed = store
        .capture(NewFact {
            provenance: Provenance::Observation,
            ..NewFact::about(subject.clone(), "the invoice is paid", date(2026, 8, 1))
        })
        .await
        .expect_err("a machine-read claim with no source is refused");
    assert!(
        matches!(unattributed, MemoryError::UnsourcedObservation),
        "the refusal is about something else: {unattributed:?}",
    );

    let read = capture(
        store,
        NewFact {
            provenance: Provenance::Observation,
            fields: [
                (READ_FROM.to_string(), "the ledger app".to_string()),
                (READ_REF.to_string(), "invoice-4471".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(subject.clone(), "the invoice is paid", date(2026, 8, 1))
        },
    )
    .await;
    assert_eq!(read.provenance, Provenance::Observation);
    assert_eq!(
        read.standing,
        Standing::Settled,
        "a confident read of a system of record reads back as a hypothesis",
    );
    assert_eq!(
        read_back(store, &subject, &read.id).await.provenance,
        Provenance::Observation,
        "the provenance did not survive the store",
    );

    // **The rule reaches only the claims it is about.** An ordinary
    // derivation names no source and is written as it always was — without
    // this, the refusal above passes against a store demanding a source
    // from everything.
    capture(
        store,
        NewFact::about(
            subject.clone(),
            "so the account is square",
            date(2026, 8, 2),
        ),
    )
    .await;

    // **The leg a change reaches.** Edit the machine-read claim down to a
    // derivation and the source stops being required: what is held to the
    // rule is the claim's provenance now, not the one it was written with.
    let softened = edit(
        store,
        &read.address(),
        FactPatch {
            provenance: Some(Provenance::Inference),
            clear_fields: vec![READ_FROM.to_string(), READ_REF.to_string()],
            ..Default::default()
        },
    )
    .await;
    assert_eq!(softened.provenance, Provenance::Inference);
    assert!(
        !softened.fields.contains_key("read_from"),
        "the source stayed on a claim that is no longer machine-read: {softened:?}",
    );

    // **And the leg that reaches the same change the other way.** The rule
    // is about what a claim IS, so it binds every path that can make one a
    // machine read — not only the one that writes it first. A guard on
    // capture alone lets a guess become a system read of a system nobody
    // named, and the value outranks the honest guesses beside it.
    let guessed = capture(
        store,
        NewFact::about(
            subject.clone(),
            "the balance looks settled",
            date(2026, 8, 3),
        ),
    )
    .await;
    let hardened = store
        .update_fact(
            &guessed.address(),
            FactPatch {
                provenance: Some(Provenance::Observation),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("a claim moved to a machine read with no source is refused");
    assert!(
        matches!(hardened, MemoryError::UnsourcedObservation),
        "the refusal is about something else: {hardened:?}",
    );
    assert_eq!(
        read_back(store, &subject, &guessed.id).await.provenance,
        Provenance::Inference,
        "the refused edit moved the claim anyway",
    );

    // The positive it rests on: the same move, naming the system. Without
    // this the refusal passes on a store that turns every edit away.
    let attributed = edit(
        store,
        &guessed.address(),
        FactPatch {
            provenance: Some(Provenance::Observation),
            fields: [("read_from".to_string(), "the ledger app".to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(attributed.provenance, Provenance::Observation);

    // **A claim that already names its system may be moved without naming
    // it again.** What the rule protects is an attribution ON THE RECORD,
    // and this record has one — so the question is asked of the claim as it
    // will stand, never of the patch alone.
    let softened_again = edit(
        store,
        &attributed.address(),
        FactPatch {
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(softened_again.provenance, Provenance::Inference);
    let re_hardened = edit(
        store,
        &attributed.address(),
        FactPatch {
            provenance: Some(Provenance::Observation),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        re_hardened.provenance,
        Provenance::Observation,
        "a claim carrying its source already does not have to name it twice",
    );

    // **And the same rule reached from the fields.** Taking the source off
    // a claim that stays a machine read leaves exactly the state the rule
    // forbids, so it is refused for the same reason.
    let stripped = store
        .update_fact(
            &attributed.address(),
            FactPatch {
                clear_fields: vec!["read_from".to_string()],
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("taking the source off a machine read is refused");
    assert!(
        matches!(stripped, MemoryError::UnsourcedObservation),
        "the refusal is about something else: {stripped:?}",
    );
}

/// TEMPORARY(9.3.5) kept witness: W: fold override of backing.
pub async fn a_folded_value_says_who_backs_it<M: Memory>(store: &M) {
    let subject = EntityId("person:contract-backing".into());
    add(
        store,
        NewEntity::new(subject.clone(), "Contract Backing", "contract-fixture"),
    )
    .await;

    // A guess first, then the user's own word: the newest write wins, and
    // it is the one whose certainty the answer must carry.
    capture(
        store,
        state(NewFact {
            provenance: Provenance::Inference,
            fields: [("rent".to_string(), "900".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                subject.clone(),
                "worked it out from the listing",
                date(2026, 5, 1),
            )
        }),
    )
    .await;
    let stated = capture(
        store,
        state(NewFact {
            provenance: Provenance::Testimony,
            standing: Some(Standing::Settled),
            fields: [("rent".to_string(), "950".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                subject.clone(),
                "their own word about the rent",
                date(2026, 6, 1),
            )
        }),
    )
    .await;

    let backing = |entity: EntityId| async move {
        store
            .backing(&entity)
            .await
            .expect("a store says what backs a folded value")
    };
    let held = backing(subject.clone()).await;
    let rent = held
        .get("rent")
        .unwrap_or_else(|| panic!("the folded value says nothing about its claim: {held:?}"));
    assert_eq!(rent.fact, stated.id, "the backing names the losing claim");
    assert_eq!(
        (rent.provenance, rent.standing),
        (Provenance::Testimony, Standing::Settled),
        "the value the user stated reads as a guess, or the other way about",
    );

    // **The leg only a change reaches.** A later guess wins the key, and the
    // certainty reported moves with it — a build that read the claim once
    // would go on reporting testimony for a value nobody stated.
    capture(
        store,
        state(NewFact {
            provenance: Provenance::Inference,
            fields: [("rent".to_string(), "975".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                subject.clone(),
                "the listing went up again",
                date(2026, 7, 1),
            )
        }),
    )
    .await;
    let held = backing(subject.clone()).await;
    let rent = held.get("rent").expect("the key is still held");
    assert_eq!(
        (rent.provenance, rent.standing),
        (Provenance::Inference, Standing::Open),
        "the certainty did not move with the write that won: {held:?}",
    );
}

/// **A summed key has no backing, because no single write won it.**
///
/// [`FieldBacking`] answers which claim a folded value came from and how
/// sure that claim was. A key whose writes are added together has no such
/// claim: the value is every write at once, so naming one of them attaches
/// a provenance and a standing that nobody stated to a number nobody wrote.
/// **That is a claim the store invents**, which is the one thing it must
/// never do.
///
/// **Three halves, and each covers a way the other two pass on a wrong
/// build.** The total says the key really is summed, or the case is about
/// an ordinary key. The absent backing is the claim. The key beside it,
/// folded the ordinary way, still reports its claim — without it the case
/// passes against a store that reports no backing at all.
///
/// The three writes carry three certainties, so a build that names one of
/// them cannot name a right answer by accident.
pub async fn a_summed_key_has_no_backing_to_report<M: Memory>(store: &M) {
    use crate::memory::types::{DeclaredType, Field, Fold, ValueType};
    let subject = EntityId("person:contract-tallied".into());
    add(
        store,
        NewEntity::new(subject.clone(), "Contract Tallied", "contract-fixture"),
    )
    .await;
    store
        .declare_type(
            DeclaredType::new(
                "contract-tallying",
                vec![
                    Field::summing("laps_swum").needed(),
                    Field::required("pool", ValueType::Text),
                ],
            ),
            None,
        )
        .await
        .expect("declaring a type should succeed");
    assert_eq!(
        store
            .declared_types()
            .await
            .expect("the roster reads")
            .iter()
            .find(|t| t.name == "contract-tallying")
            .and_then(|t| t.field("laps_swum"))
            .map(|f| f.folds),
        Some(Fold::Sum),
        "the fold survives the store, or nothing below is about a counter",
    );

    for (nth, (provenance, standing)) in [
        (Provenance::Testimony, Standing::Settled),
        (Provenance::Inference, Standing::Open),
        (Provenance::Observation, Standing::Settled),
    ]
    .into_iter()
    .enumerate()
    {
        let mut fields: std::collections::BTreeMap<String, String> = [
            ("laps_swum".to_string(), "1".to_string()),
            ("pool".to_string(), "the lido".to_string()),
        ]
        .into_iter()
        .collect();
        // A machine read names where it was read, whatever else it carries.
        if provenance == Provenance::Observation {
            fields.insert("read_from".to_string(), "the lane counter".to_string());
        }
        capture(
            store,
            NewFact {
                provenance,
                standing: Some(standing),
                sets: fields
                    .keys()
                    .filter(|key| key.as_str() != "read_from")
                    .cloned()
                    .collect(),
                fields,
                ..NewFact::about(
                    subject.clone(),
                    format!("a lap, number {}", nth + 1),
                    date(2026, 7, 1),
                )
            },
        )
        .await;
    }

    let held = store
        .fields(&subject)
        .await
        .expect("a store says what a thing holds");
    assert_eq!(
        held.get("laps_swum").map(String::as_str),
        Some("3"),
        "the writes are added together, or this case is not about a counter: {held:?}",
    );

    let backing = store
        .backing(&subject)
        .await
        .expect("a store says what backs a folded value");
    assert!(
        !backing.contains_key("laps_swum"),
        "a summed value names one claim as its backing, so a number nobody wrote carries a \
         certainty nobody stated: {backing:?}",
    );
    assert!(
        backing.contains_key("pool"),
        "…and the key folded the ordinary way still reports its claim, or this case would \
         pass against a store that reports no backing at all: {backing:?}",
    );
}

/// TEMPORARY(9.3.5) kept witness: W: fold override of built_on.
pub async fn a_claims_lineage_is_walkable_from_its_source<M: Memory>(store: &M) {
    let subject = EntityId("person:contract-lineage".into());
    add(
        store,
        NewEntity::new(subject.clone(), "Contract Lineage", "contract-fixture"),
    )
    .await;
    let source = capture(
        store,
        NewFact::about(
            subject.clone(),
            "the ferry moved to the north pier",
            date(2026, 4, 1),
        ),
    )
    .await;
    let other = capture(
        store,
        NewFact::about(
            subject.clone(),
            "the bridge is closed on Sundays",
            date(2026, 4, 1),
        ),
    )
    .await;
    let built = capture(
        store,
        NewFact {
            derived_from: Some(source.address()),
            ..NewFact::about(
                subject.clone(),
                "so the crossing is longer",
                date(2026, 4, 2),
            )
        },
    )
    .await;

    let standing_on = |address: FactAddress| async move {
        store
            .built_on(&address)
            .await
            .expect("a store answers what was built on a claim")
            .into_iter()
            .map(|fact| fact.address().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        standing_on(source.address()).await,
        vec![built.address().to_string()],
        "the claim built on this one is not found from its source's end",
    );
    assert!(
        standing_on(other.address()).await.is_empty(),
        "a claim nobody built on answers with the claims built on something else",
    );

    // **The leg that only a change can prove.** Point the derived claim at
    // the other source and it must leave the first one's answer — a walk
    // that read the pointer once and never again would keep it there.
    edit(
        store,
        &built.address(),
        FactPatch {
            derived_from: Some(other.address()),
            ..Default::default()
        },
    )
    .await;
    assert!(
        standing_on(source.address()).await.is_empty(),
        "a claim that stopped resting on this one is still found under it",
    );
    assert_eq!(
        standing_on(other.address()).await,
        vec![built.address().to_string()],
        "…and it is not found under the source it now names",
    );

    // **Archive is a visibility switch, not a validity gate.** A claim that
    // was taken back is still there — retraction is a state, not a
    // deletion — and it may still be what another claim rests on. Refusing
    // it would make archiving decide what may be cited, which is the
    // validity gate this store just stopped being.
    let withdrawn = capture(
        store,
        NewFact::about(subject.clone(), "the pier is open again", date(2026, 4, 3)),
    )
    .await;
    store
        .retract(
            &withdrawn.address(),
            Some("misread the notice"),
            date(2026, 4, 4),
            &other_caller(),
            None,
        )
        .await
        .expect("the retraction lands");
    let resting_on_archived = capture(
        store,
        NewFact {
            derived_from: Some(withdrawn.address()),
            ..NewFact::about(
                subject.clone(),
                "so the crossing is short again",
                date(2026, 4, 5),
            )
        },
    )
    .await;
    assert_eq!(
        resting_on_archived.derived_from.map(|a| a.to_string()),
        Some(withdrawn.address().to_string()),
        "a claim citing an archived source must still be allowed to name it",
    );

    // **The same permission reached by an EDIT.** A pointer set on a claim
    // that already exists lands the store in the identical state a capture
    // would, so a check on one path alone leaves the other one open — and
    // the edit is the path a session takes when it works out where a claim
    // came from after writing it.
    let repointed = edit(
        store,
        &built.address(),
        FactPatch {
            derived_from: Some(withdrawn.address()),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        repointed.derived_from.map(|a| a.to_string()),
        Some(withdrawn.address().to_string()),
        "an edit citing an archived source must still be allowed to name it",
    );
    assert_eq!(
        read_back(store, &subject, &built.id)
            .await
            .derived_from
            .map(|a| a.to_string()),
        Some(withdrawn.address().to_string()),
        "…and the pointer the edit set is what a later read sees",
    );

    // **The positive it depends on**: the same claim goes through when it
    // names a source that still stands. Without this, the refusals above
    // pass against a store that refuses every lineage pointer.
    capture(
        store,
        NewFact {
            derived_from: Some(other.address()),
            ..NewFact::about(
                subject.clone(),
                "so the timetable changed",
                date(2026, 4, 5),
            )
        },
    )
    .await;
}

/// TEMPORARY(9.3.5) kept witness: W: fold override of referring_to.
pub async fn referring_to_answers_from_the_far_end<M: Memory>(store: &M) {
    let gate = EntityId("event:contract-krusty-fest".into());
    let other = EntityId("event:contract-leaving-party".into());
    let holder = EntityId("person:contract-milhouse".into());
    let bystander = EntityId("person:contract-otto".into());
    for (id, name) in [
        (&gate, "Contract Krusty Fest"),
        (&other, "Contract Leaving Party"),
        (&holder, "Contract Milhouse"),
        (&bystander, "Contract Otto"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }

    let held = capture(
        store,
        NewFact {
            fields: [("admits".to_string(), gate.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(holder.clone(), "holds a full pass", date(2026, 8, 1))
        },
    )
    .await;
    capture(
        store,
        NewFact {
            fields: [("admits".to_string(), other.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                bystander.clone(),
                "holds a pass to the other one",
                date(2026, 8, 1),
            )
        },
    )
    .await;

    let pointing = store
        .referring_to(&gate)
        .await
        .expect("a store answers who points here");
    assert_eq!(
        pointing
            .iter()
            .map(|fact| fact.address().to_string())
            .collect::<Vec<_>>(),
        vec![held.address().to_string()],
        "the record naming this handle comes back, and the one naming another does not",
    );

    // **A key pointed elsewhere stops pointing here.** The write that named
    // the gate is still in the store; the record is not carrying it any
    // more, and that is what the answer follows.
    edit(
        store,
        &held.address(),
        FactPatch {
            fields: [("admits".to_string(), other.to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        },
    )
    .await;
    assert!(
        store
            .referring_to(&gate)
            .await
            .expect("a store answers who points here")
            .is_empty(),
        "a key that was pointed somewhere else still points here",
    );

    // **Every status comes back, retracted included**, because this read
    // serves history as often as current truth. **A reader of current truth
    // has to filter for itself**, and it can only do that if the store says
    // what state each record is in rather than deciding for it.
    let withdrawn = capture(
        store,
        NewFact {
            fields: [("admits".to_string(), gate.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bystander.clone(), "was given a pass", date(2026, 8, 1))
        },
    )
    .await;
    store
        .retract(
            &withdrawn.address(),
            Some("never issued"),
            date(2026, 8, 2),
            &other_caller(),
            None,
        )
        .await
        .expect("the retraction lands");
    let after = store
        .referring_to(&gate)
        .await
        .expect("a store answers who points here");
    let taken_back = after
        .iter()
        .find(|fact| fact.id == withdrawn.id)
        .unwrap_or_else(|| panic!("the withdrawn record is not in the answer: {after:?}"));
    assert_eq!(
        taken_back.status,
        FactStatus::Archived,
        "the answer hides what state a record is in, so no reader above can filter on it",
    );
}

/// **A reference key is stored as the target's permanent id and read back as
/// its handle, so a read that asks for a handle has to match both.** The
/// declared key is the shape the build ships for an entitlement's `admits`;
/// the undeclared one is the shape the case above covers, and it is here
/// again so the two are asked of one store in one answer.
pub async fn referring_to_follows_a_declared_reference_key<M: Memory>(store: &M) {
    store
        .declare_type(
            DeclaredType::new(
                "contract-pointing",
                vec![Field::required("contract_points_at", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("the declaration lands");
    let gate = EntityId("event:contract-declared-gate".into());
    let other = EntityId("event:contract-declared-other".into());
    let holder = EntityId("person:contract-declared-holder".into());
    let plain = EntityId("person:contract-undeclared-keyholder".into());
    let bystander = EntityId("person:contract-declared-bystander".into());
    for (id, name) in [
        (&gate, "Contract Declared Gate"),
        (&other, "Contract Declared Other"),
        (&holder, "Contract Declared Holder"),
        (&plain, "Contract Declared Plain Holder"),
        (&bystander, "Contract Declared Bystander"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let pointing_through =
        |key: &str, target: &EntityId| -> std::collections::BTreeMap<String, String> {
            [(key.to_string(), target.to_string())]
                .into_iter()
                .collect()
        };

    let declared = capture(
        store,
        NewFact {
            fields: pointing_through("contract_points_at", &gate),
            ..NewFact::about(
                holder.clone(),
                "points through a declared key",
                date(2026, 8, 1),
            )
        },
    )
    .await;
    let undeclared = capture(
        store,
        NewFact {
            fields: pointing_through("contract_names", &gate),
            ..NewFact::about(
                plain.clone(),
                "points through an undeclared key",
                date(2026, 8, 1),
            )
        },
    )
    .await;
    capture(
        store,
        NewFact {
            fields: pointing_through("contract_points_at", &other),
            ..NewFact::about(
                bystander.clone(),
                "points at the other one",
                date(2026, 8, 1),
            )
        },
    )
    .await;

    let mut found: Vec<String> = store
        .referring_to(&gate)
        .await
        .expect("a store answers who points here")
        .iter()
        .map(|fact| fact.address().to_string())
        .collect();
    found.sort();
    let mut expected = vec![
        declared.address().to_string(),
        undeclared.address().to_string(),
    ];
    expected.sort();
    assert_eq!(
        found, expected,
        "a record pointing through a declared reference key is found beside one pointing through an \
         undeclared key, and the record pointing at the other target is not",
    );
}

/// **A reference to a thing that was renamed is found under the handle the
/// thing wears now.** A declared reference is stored as the target's permanent
/// id and read back as its current handle, so the far end of the link has to
/// follow a rename. A record pointing at some other thing is not in the
/// answer, so a store that returned every holder cannot pass.
pub async fn referring_to_finds_a_reference_to_a_renamed_target<M: Memory>(store: &M) {
    store
        .declare_type(
            DeclaredType::new(
                "contract-renamed-pointing",
                vec![Field::required(
                    "contract_renamed_points_at",
                    ValueType::Reference,
                )],
            ),
            None,
        )
        .await
        .expect("the declaration lands");
    let was = EntityId("event:contract-renamed-gate-was".into());
    let now = EntityId("event:contract-renamed-gate-now".into());
    let other = EntityId("event:contract-renamed-other".into());
    let holder = EntityId("person:contract-renamed-holder".into());
    let bystander = EntityId("person:contract-renamed-bystander".into());
    for (id, name) in [
        (&was, "Contract Renamed Gate Was"),
        (&other, "Contract Renamed Other"),
        (&holder, "Contract Renamed Holder"),
        (&bystander, "Contract Renamed Bystander"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let pointing_at = |target: &EntityId| -> std::collections::BTreeMap<String, String> {
        [("contract_renamed_points_at".to_string(), target.to_string())]
            .into_iter()
            .collect()
    };
    let held = capture(
        store,
        NewFact {
            fields: pointing_at(&was),
            ..NewFact::about(
                holder.clone(),
                "points at the gate before it is renamed",
                date(2026, 8, 1),
            )
        },
    )
    .await;
    capture(
        store,
        NewFact {
            fields: pointing_at(&other),
            ..NewFact::about(
                bystander.clone(),
                "points at the other one",
                date(2026, 8, 1),
            )
        },
    )
    .await;

    store
        .rename_entity(
            &was,
            &now,
            None,
            date(2026, 8, 2),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename lands")
        .written()
        .expect("nothing collides with the new handle");

    let found: Vec<String> = store
        .referring_to(&now)
        .await
        .expect("a store answers who points here")
        .iter()
        .map(|fact| fact.address().to_string())
        .collect();
    assert_eq!(
        found,
        vec![held.address().to_string()],
        "the record pointing at the renamed gate is found under its current handle, and the one \
         pointing at the other target is not",
    );
}

/// **Undoing the newest manager cannot close a loop, whichever way it is undone.**
/// A thing that reports to somebody holds that in its newest claim, and taking
/// the claim back, by retracting it or by archiving it, leaves the fold on the
/// manager an older claim named. That manager is read from the fold after the
/// undo, and a store keeps it as an id. So the undo is judged on the handle that
/// id answers to, or a loop gets through the one door that names no manager.
///
/// Both ways, on a chain of their own each. One bot is moved under another that
/// reports to the first, which lands because the first has since moved up; then
/// taking back that move would put it under the bot that is now under it. The
/// refusal is the cycle, and the fold stays where it was. The edit that makes the
/// second step possible lands first, so a store that refused everything would not
/// pass.
pub async fn undoing_the_newest_manager_cannot_close_a_loop<M: Memory>(store: &M) {
    for (chain, archive) in [
        (
            [
                ("bot:contract-loop-tundra", "Lighthouse"),
                ("bot:contract-loop-savanna", "Quarry"),
                ("bot:contract-loop-glacier", "Windmill"),
            ],
            false,
        ),
        (
            [
                ("bot:contract-loop-orchard", "Harbour"),
                ("bot:contract-loop-quagmire", "Bakery"),
                ("bot:contract-loop-lagoon", "Observatory"),
            ],
            true,
        ),
    ] {
        let [top, mid, low] = chain.map(|(handle, _)| EntityId(handle.into()));
        for (id, (_, name)) in [&top, &mid, &low].into_iter().zip(chain) {
            add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
        }
        let reporting = |manager: &EntityId| -> std::collections::BTreeMap<String, String> {
            [(crate::memory::REPORTS_TO.to_string(), manager.to_string())]
                .into_iter()
                .collect()
        };
        // mid reports to top, and low to mid. A fresh capture guards nothing.
        let mid_claim = capture(
            store,
            state(NewFact {
                fields: reporting(&top),
                ..NewFact::about(mid.clone(), "mid reports to top", date(2026, 10, 1))
            }),
        )
        .await;
        capture(
            store,
            state(NewFact {
                fields: reporting(&mid),
                ..NewFact::about(low.clone(), "low reports to mid", date(2026, 10, 1))
            }),
        )
        .await;
        // low's newest claim moves it up to top.
        let newest = capture(
            store,
            state(NewFact {
                fields: reporting(&top),
                ..NewFact::about(low.clone(), "low moves up to top", date(2026, 10, 2))
            }),
        )
        .await;
        // Now mid can be placed under low: low is under top, so nothing loops.
        store
            .update_fact(
                &mid_claim.address(),
                state_patch(FactPatch {
                    fields: reporting(&low),
                    ..Default::default()
                }),
                &top,
            )
            .await
            .expect("top is above mid and may place it under low")
            .written()
            .expect("the guard must not block a superior");

        // Taking back low's move would put low under mid again, and mid is
        // under low.
        let undone = if archive {
            store
                .update_fact(
                    &newest.address(),
                    FactPatch {
                        status: Some(FactStatus::Archived),
                        ..Default::default()
                    },
                    &top,
                )
                .await
                .map(|_| ())
        } else {
            store
                .retract(
                    &newest.address(),
                    Some("a mistake"),
                    date(2026, 10, 3),
                    &top,
                    None,
                )
                .await
                .map(|_| ())
        };
        let way = if archive { "archiving" } else { "retracting" };
        assert!(
            matches!(undone, Err(MemoryError::ChartCycle { .. })),
            "{way} low's move up would put it under mid, which is under low, and must be \
             refused as a cycle: {undone:?}",
        );
        let fields = thing_fields(store, &low).await;
        assert_eq!(
            fields.get(crate::memory::REPORTS_TO),
            Some(&top.to_string()),
            "{way} was refused, so low still reports to top: {fields:?}",
        );
    }
}

/// **A manager folded into another is still a manager, and the chain goes on
/// through the one it became.** A report keeps the id of the manager it named, and
/// a fold leaves that bot's row in place, forwarding, with its claims moved to the
/// survivor. A chain that stopped at the forwarding row would end there, and the
/// bot above the survivor would lose the permission it had before the fold.
///
/// The positive is the whole case: after the fold, the bot above the survivor
/// moves the report, which lands. Without the fold the same move lands too, so
/// the case is about the fold and nothing else.
pub async fn a_manager_folded_into_another_keeps_its_reports_in_the_chain<M: Memory>(store: &M) {
    let top = EntityId("bot:contract-fold-summit".into());
    let survivor = EntityId("bot:contract-fold-ridge".into());
    let duplicate = EntityId("bot:contract-fold-spur".into());
    let low = EntityId("bot:contract-fold-gully".into());
    for (id, name) in [
        (&top, "Compass"),
        (&survivor, "Kettle"),
        (&duplicate, "Lantern"),
        (&low, "Ledger"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let reporting = |manager: &EntityId| -> std::collections::BTreeMap<String, String> {
        [(crate::memory::REPORTS_TO.to_string(), manager.to_string())]
            .into_iter()
            .collect()
    };
    capture(
        store,
        state(NewFact {
            fields: reporting(&top),
            ..NewFact::about(
                survivor.clone(),
                "ridge reports to summit",
                date(2026, 10, 1),
            )
        }),
    )
    .await;
    let placed = capture(
        store,
        state(NewFact {
            fields: reporting(&duplicate),
            ..NewFact::about(low.clone(), "gully reports to spur", date(2026, 10, 1))
        }),
    )
    .await;

    // The duplicate is folded into the survivor. Gully still names the duplicate.
    store
        .merge(&duplicate, &survivor, None, date(2026, 10, 2), &top, None)
        .await
        .expect("a duplicate with nothing guarded folds into its survivor");

    let moved = store
        .update_fact(
            &placed.address(),
            state_patch(FactPatch {
                fields: reporting(&top),
                ..Default::default()
            }),
            &top,
        )
        .await;
    assert!(
        matches!(moved, Ok(Guarded::Written(_))),
        "summit is above ridge, which spur became, so it is above gully and may move it: \
         {moved:?}",
    );
    let fields = thing_fields(store, &low).await;
    assert_eq!(
        fields.get(crate::memory::REPORTS_TO),
        Some(&top.to_string()),
        "gully now reports to summit: {fields:?}",
    );
}

/// **Saying the same manager again is not a change, and the bot above may say it.**
/// A store keeps the id of the manager and a caller sends the handle, so the two
/// differ as text while naming one bot. The guard has to compare what they name:
/// read as a change, a restatement is asked who may make it, with no chart read
/// for a change that is not there, and even the manager above is refused.
///
/// The positive is the whole case: the write lands, and the fold still names the
/// same manager afterwards. A write that moves the bot to somebody else is held
/// to the chain as before, in the case above.
pub async fn restating_the_same_manager_is_not_a_change<M: Memory>(store: &M) {
    let top = EntityId("bot:contract-restate-fjord".into());
    let mid = EntityId("bot:contract-restate-mesa".into());
    let low = EntityId("bot:contract-restate-canyon".into());
    for (id, name) in [(&top, "Cormorant"), (&mid, "Anvil"), (&low, "Thimble")] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let reporting = |manager: &EntityId| -> std::collections::BTreeMap<String, String> {
        [(crate::memory::REPORTS_TO.to_string(), manager.to_string())]
            .into_iter()
            .collect()
    };
    capture(
        store,
        state(NewFact {
            fields: reporting(&top),
            ..NewFact::about(mid.clone(), "mid reports to top", date(2026, 10, 1))
        }),
    )
    .await;
    let placed = capture(
        store,
        state(NewFact {
            fields: reporting(&mid),
            ..NewFact::about(low.clone(), "low reports to mid", date(2026, 10, 1))
        }),
    )
    .await;
    for (who, caller) in [("its manager", &mid), ("the bot above its manager", &top)] {
        let restated = store
            .update_fact(
                &placed.address(),
                state_patch(FactPatch {
                    fields: reporting(&mid),
                    ..Default::default()
                }),
                caller,
            )
            .await;
        assert!(
            matches!(restated, Ok(Guarded::Written(_))),
            "{who} restating the manager low already has changes nothing and must land: \
             {restated:?}",
        );
        let fields = thing_fields(store, &low).await;
        assert_eq!(
            fields.get(crate::memory::REPORTS_TO),
            Some(&mid.to_string()),
            "low still reports to mid after {who} restated it: {fields:?}",
        );
    }
}

/// **A merge cannot make a bot its own manager through the forwarding alone.**
///
/// The survivor reports to a bot that reports to the duplicate. The duplicate
/// carries no `reports_to` of its own, so nothing it holds says anything about
/// the chart, and the fold would re-point the bot's report at the survivor and
/// leave the survivor above itself. The merge is refused with the cycle refusal
/// and nothing moves. The positive beside it: a merge of two bots on nobody's
/// chain above each other lands.
pub async fn a_merge_cannot_fold_a_bot_into_one_that_sits_below_it<M: Memory>(store: &M) {
    let duplicate = EntityId("bot:contract-chart-fold-dupe".into());
    let between = EntityId("bot:contract-chart-fold-between".into());
    let survivor = EntityId("bot:contract-chart-fold-keeper".into());
    let spare = EntityId("bot:contract-chart-fold-lone".into());
    let spare_survivor = EntityId("bot:contract-chart-fold-other".into());
    for (id, name) in [
        (&duplicate, "Fold Dupe"),
        (&between, "Fold Between"),
        (&survivor, "Fold Keeper"),
        (&spare, "Fold Lone"),
        (&spare_survivor, "Fold Other"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let reporting = |manager: &EntityId| -> std::collections::BTreeMap<String, String> {
        [(crate::memory::REPORTS_TO.to_string(), manager.to_string())]
            .into_iter()
            .collect()
    };
    // The survivor reports to `between`, which reports to the duplicate.
    for (bot, manager, what) in [
        (&between, &duplicate, "basement reports to midway"),
        (&survivor, &between, "apex reports to basement"),
    ] {
        capture(
            store,
            state(NewFact {
                fields: reporting(manager),
                ..NewFact::about(bot.clone(), what, date(2026, 10, 1))
            }),
        )
        .await;
    }

    let refused = store
        .merge(
            &duplicate,
            &survivor,
            None,
            date(2026, 10, 2),
            &survivor,
            None,
        )
        .await;
    assert!(
        matches!(refused, Err(MemoryError::ChartCycle { .. })),
        "a merge that leaves the survivor above itself must be the cycle refusal: {refused:?}"
    );
    let still = thing_fields(store, &survivor).await;
    assert_eq!(
        still.get(crate::memory::REPORTS_TO),
        Some(&between.to_string()),
        "the refused merge moved nothing: {still:?}"
    );
    assert!(
        store
            .list_entities(None)
            .await
            .expect("the roster reads")
            .iter()
            .any(|entity| entity.id == duplicate && entity.merged_into.is_none()),
        "and the duplicate is still its own thing"
    );

    store
        .merge(
            &spare,
            &spare_survivor,
            None,
            date(2026, 10, 2),
            &spare_survivor,
            None,
        )
        .await
        .expect("a merge of two bots on nobody's chain lands");
}

/// TEMPORARY(9.3.4) kept witness: W per backend: refuses_unlicensed_write (update, retract).
/// **Each edit, retraction and merge judges the chart inside its write.**
/// Only a managed bot's chain moves it; only the assistant adopts an unmanaged
/// leaf. Refused and permitted callers are paired, and cycles answer rather
/// than hanging.
pub async fn the_chart_is_judged_against_the_chain_read_inside_the_write<M: Memory>(store: &M) {
    let top = EntityId("bot:contract-chart-apex".into());
    let mid = EntityId("bot:contract-chart-midway".into());
    let low = EntityId("bot:contract-chart-basement".into());
    let stranger = EntityId("bot:contract-chart-outsider".into());
    let orphan = EntityId("bot:contract-chart-foundling".into());
    let orphan_two = EntityId("bot:contract-chart-waif".into());
    let donor = EntityId("bot:contract-chart-benefactor".into());
    let head = EntityId(crate::memory::ASSISTANT.into());
    for (id, name) in [
        (&top, "Apex"),
        (&mid, "Midway"),
        (&low, "Basement"),
        (&stranger, "Outsider"),
        (&orphan, "Foundling"),
        (&orphan_two, "Waif"),
        (&donor, "Benefactor"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    ensure(store, &head).await;
    let reporting = |manager: &EntityId| -> std::collections::BTreeMap<String, String> {
        [(crate::memory::REPORTS_TO.to_string(), manager.to_string())]
            .into_iter()
            .collect()
    };
    // Fresh captures lay down mid -> top and low -> mid.
    capture(
        store,
        state(NewFact {
            fields: reporting(&top),
            ..NewFact::about(mid.clone(), "mid reports to top", date(2026, 10, 1))
        }),
    )
    .await;
    let placed = capture(
        store,
        state(NewFact {
            fields: reporting(&mid),
            ..NewFact::about(low.clone(), "low reports to mid", date(2026, 10, 1))
        }),
    )
    .await;
    let to = |manager: &EntityId| {
        state_patch(FactPatch {
            fields: reporting(manager),
            ..Default::default()
        })
    };
    let refused_for = |who: &str, err: &MemoryError| {
        assert!(
            matches!(err, MemoryError::KeyNotYours { .. }),
            "{who}: expected KeyNotYours, got {err:?}"
        );
    };

    // ── an edit: only the chain changes a manager ───────────────────────────
    for outsider in [&stranger, &low] {
        let err = store
            .update_fact(&placed.address(), to(&top), outsider)
            .await
            .expect_err("a bot outside the chain cannot move low in the chart");
        refused_for(outsider.as_str(), &err);
    }
    store
        .update_fact(&placed.address(), to(&top), &mid)
        .await
        .expect("mid is above low and moves it up")
        .written()
        .expect("the guard must not block a superior");
    store
        .update_fact(&placed.address(), to(&mid), &top)
        .await
        .expect("top is above low and may move it back")
        .written()
        .expect("the guard must not block a superior");

    // ── a cycle is refused whoever asks ─────────────────────────────────────
    let upside_down = capture(
        store,
        NewFact::about(top.clone(), "top has no manager yet", date(2026, 10, 2)),
    )
    .await;
    for caller in [&low, &top, &stranger] {
        let err = store
            .update_fact(&upside_down.address(), to(&low), caller)
            .await
            .expect_err("a bot cannot be put under one of its own reports");
        assert!(
            matches!(err, MemoryError::ChartCycle { .. }),
            "{caller}: expected ChartCycle, got {err:?}"
        );
    }

    // ── adoption: a non-head refuses; the assistant places the leaf ──────────
    let adopted = capture(
        store,
        NewFact::about(orphan.clone(), "orphan has no manager", date(2026, 10, 2)),
    )
    .await;
    let err = store
        .update_fact(&adopted.address(), to(&mid), &stranger)
        .await
        .expect_err("a stranger cannot place an orphan under mid");
    refused_for("stranger", &err);
    let err = store
        .update_fact(&adopted.address(), to(&mid), &mid)
        .await
        .expect_err("mid cannot adopt the orphan by naming itself");
    refused_for("mid", &err);
    store
        .update_fact(&adopted.address(), to(&mid), &head)
        .await
        .expect("the assistant adopts")
        .written()
        .expect("written");

    // ── a retraction: taking back a manager is a change to the chart ────────
    let err = store
        .retract(
            &placed.address(),
            Some("a mistake"),
            date(2026, 10, 3),
            &stranger,
            None,
        )
        .await
        .expect_err("a stranger cannot take back low's manager");
    refused_for("stranger", &err);
    store
        .retract(
            &placed.address(),
            Some("a mistake"),
            date(2026, 10, 3),
            &top,
            None,
        )
        .await
        .expect("top is above low and may take its manager back");

    // ── a merge: a manager arrives folded in from another thing ─────────────
    capture(
        store,
        state(NewFact {
            fields: reporting(&mid),
            ..NewFact::about(donor.clone(), "donor reports to mid", date(2026, 10, 4))
        }),
    )
    .await;
    let err = store
        .merge(
            &donor,
            &orphan_two,
            None,
            date(2026, 10, 4),
            &stranger,
            None,
        )
        .await
        .expect_err("a stranger cannot place orphan two under mid by merging");
    assert!(
        matches!(err, MemoryError::MergeCarriesGuardedKeys { .. }),
        "expected MergeCarriesGuardedKeys, got {err:?}"
    );
    store
        .merge(&donor, &orphan_two, None, date(2026, 10, 4), &head, None)
        .await
        .expect("the assistant adopts orphan two by merging its donor in");

    // ── a chart that loops answers instead of hanging ───────────────────────
    let one = EntityId("bot:contract-chart-ouroboros".into());
    let two = EntityId("bot:contract-chart-tailbiter".into());
    for (id, name) in [(&one, "Ouroboros"), (&two, "Tailbiter")] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let looped = capture(
        store,
        state(NewFact {
            fields: reporting(&two),
            ..NewFact::about(one.clone(), "one reports to two", date(2026, 10, 5))
        }),
    )
    .await;
    capture(
        store,
        state(NewFact {
            fields: reporting(&one),
            ..NewFact::about(two.clone(), "two reports to one", date(2026, 10, 5))
        }),
    )
    .await;
    let err = store
        .update_fact(&looped.address(), to(&top), &stranger)
        .await
        .expect_err("a stranger cannot move a bot in a looped chart");
    refused_for("stranger", &err);
}

/// TEMPORARY(9.3.5) kept witness: W per backend: refuses_unlicensed_write (merge).
/// **A merge into the caller's own bot cannot carry a ceiling onto it, and the
/// store decides that itself.** A caller-side check made before the merge
/// leaves a gap a second session of the same bot can write a ceiling into, so
/// the refusal has to come out of the merge. Nothing moves on a refusal. A
/// duplicate with no ceiling merges into the same bot, and the same duplicate
/// merges when somebody else is the caller, so the refusal cannot be a merge
/// that never runs.
pub async fn a_merge_into_the_callers_own_bot_cannot_carry_a_ceiling_onto_it<M: Memory>(store: &M) {
    let keeper = EntityId("bot:contract-merge-ceiling-keeper".into());
    let carrier = EntityId("bot:contract-merge-ceiling-carrier".into());
    let plain = EntityId("bot:contract-merge-ceiling-plain".into());
    for (id, name) in [
        (&keeper, "Contract Merge Ceiling Keeper"),
        (&carrier, "Contract Merge Ceiling Carrier"),
        (&plain, "Contract Merge Ceiling Plain"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "5".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(carrier.clone(), "capacity is five", date(2026, 10, 1))
        }),
    )
    .await;

    let refused = store
        .merge(&carrier, &keeper, None, date(2026, 10, 2), &keeper, None)
        .await
        .expect_err("a merge into the caller's own bot must not carry a ceiling onto it");
    assert!(
        matches!(
            &refused,
            MemoryError::MergeCarriesGuardedKeys { duplicate, survivor, keys, .. }
                if duplicate == carrier.as_str()
                    && survivor == keeper.as_str()
                    && keys.contains(THOUGHT_CAPACITY)
        ),
        "expected MergeCarriesGuardedKeys naming both bots and the key, got {refused:?}",
    );
    assert!(
        !store
            .fields(&keeper)
            .await
            .expect("the store answers")
            .contains_key(THOUGHT_CAPACITY),
        "the refused merge carried the ceiling onto the caller's own bot",
    );
    assert!(
        store
            .fields(&carrier)
            .await
            .expect("the store answers")
            .contains_key(THOUGHT_CAPACITY),
        "the refused merge moved something off the duplicate",
    );

    store
        .merge(&plain, &keeper, None, date(2026, 10, 3), &keeper, None)
        .await
        .expect("a duplicate carrying no ceiling merges into the caller's own bot");
    store
        .merge(
            &carrier,
            &keeper,
            None,
            date(2026, 10, 4),
            &other_caller(),
            None,
        )
        .await
        .expect("the same merge lands when somebody else is the caller");
    assert_eq!(
        store
            .fields(&keeper)
            .await
            .expect("the store answers")
            .get(THOUGHT_CAPACITY)
            .map(String::as_str),
        Some("5"),
        "a merge made by somebody else carries the ceiling",
    );
}

/// **A record that lists several targets under one declared reference key is
/// found from each of them.** A list is stored as its items joined, and a read
/// that compared the whole joined value to one handle would find a record only
/// when it listed that handle alone. A record listing a different target is not
/// in the answer.
pub async fn referring_to_finds_a_target_named_in_a_list_of_references<M: Memory>(store: &M) {
    store
        .declare_type(
            DeclaredType::new(
                "contract-listing",
                vec![Field::listing(
                    "contract_list_points_at",
                    ValueType::Reference,
                )],
            ),
            None,
        )
        .await
        .expect("the declaration lands");
    let first = EntityId("event:contract-listed-first".into());
    let second = EntityId("event:contract-listed-second".into());
    let third = EntityId("event:contract-listed-third".into());
    let holder = EntityId("person:contract-listed-holder".into());
    let bystander = EntityId("person:contract-listed-bystander".into());
    for (id, name) in [
        (&first, "Contract Listed First"),
        (&second, "Contract Listed Second"),
        (&third, "Contract Listed Third"),
        (&holder, "Contract Listed Holder"),
        (&bystander, "Contract Listed Bystander"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let listing = |targets: &[&EntityId]| -> std::collections::BTreeMap<String, String> {
        [(
            "contract_list_points_at".to_string(),
            targets
                .iter()
                .map(|target| target.to_string())
                .collect::<Vec<_>>()
                .join(", "),
        )]
        .into_iter()
        .collect()
    };
    let held = capture(
        store,
        NewFact {
            fields: listing(&[&first, &second]),
            ..NewFact::about(holder.clone(), "lists two of them", date(2026, 8, 1))
        },
    )
    .await;
    let alone = capture(
        store,
        NewFact {
            fields: listing(&[&third]),
            ..NewFact::about(bystander.clone(), "lists the third alone", date(2026, 8, 1))
        },
    )
    .await;

    let found = |target: &EntityId| {
        let target = target.clone();
        async move {
            store
                .referring_to(&target)
                .await
                .expect("a store answers who points here")
                .iter()
                .map(|fact| fact.address().to_string())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(
        found(&first).await,
        vec![held.address().to_string()],
        "the record listing two targets is found from the first of them",
    );
    assert_eq!(
        found(&second).await,
        vec![held.address().to_string()],
        "…and from the second",
    );
    assert_eq!(
        found(&third).await,
        vec![alone.address().to_string()],
        "…and a record listing only the third is found from the third, and is not the one \
         listing the other two",
    );
}

/// **A work item's status lands whatever word it holds, and the lists that
/// name the words are guarded when they are written.**
///
/// A declared named set never refuses a write: the word lands on a work item or
/// project under a board that lists it, under one that does not, and under none.
/// What stays refused is a project's list of columns that drops a shipped
/// status, and a mapping that gives a shipped word another meaning. The
/// instance's own list ADDS words beside the shipped five and need not repeat
/// them.
pub async fn a_work_items_status_lands_whatever_word_it_holds<M: Memory>(store: &M) {
    crate::memory::kinds::seed(store)
        .await
        .expect("the kinds are seeded");
    let board = EntityId("project:contract-columns-board".into());
    let plain = EntityId("project:contract-columns-plain".into());
    let in_board = EntityId("work:contract-columns-in-board".into());
    let in_plain = EntityId("work:contract-columns-in-plain".into());
    let loose = EntityId("work:contract-columns-loose".into());
    let instance = EntityId("topic:contract-status-words".into());
    for (id, name, parent) in [
        (&board, "Contract Columns Board", None),
        (&plain, "Contract Columns Plain", None),
        (&in_board, "Contract Columns In Board", Some(&board)),
        (&in_plain, "Contract Columns In Plain", Some(&plain)),
        (&loose, "Contract Columns Loose", None),
        (&instance, "Contract Status Words", None),
    ] {
        add(
            store,
            NewEntity {
                parent: parent.cloned(),
                ..NewEntity::new(id.clone(), name, "contract-fixture")
            },
        )
        .await;
    }
    let status_on = |thing: &EntityId, status: &str| {
        state(NewFact {
            fields: [("status".to_string(), status.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(thing.clone(), "where it stands", date(2026, 10, 1))
        })
    };
    let columns_on = |holder: &EntityId, columns: &str| {
        state(NewFact {
            fields: [("columns".to_string(), columns.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(holder.clone(), "the columns", date(2026, 10, 1))
        })
    };
    let word_on = |holder: &EntityId, word: &str, meaning: &str| {
        state(NewFact {
            fields: [(format!("status_word/{word}"), meaning.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(holder.clone(), "what a word means", date(2026, 10, 1))
        })
    };

    // ① A project's list that drops a shipped status is refused, and the refusal
    // names the five. Nothing is stored.
    let (holder, kind) = (&board, "project");
    let refused = store
        .capture(columns_on(holder, "someday, next, now, done"))
        .await
        .expect_err("a list without 'waiting' is not a superset of the shipped five");
    let MemoryError::BreaksType {
        name, key, wanted, ..
    } = &refused
    else {
        panic!("expected BreaksType, got {refused:?}");
    };
    assert_eq!((name.as_str(), key.as_str()), (kind, "columns"));
    for shipped in crate::memory::kinds::WORK_STATUSES {
        assert!(
            wanted.contains(shipped),
            "the refusal names '{shipped}': {wanted}"
        );
    }
    assert!(
        !store
            .fields(holder)
            .await
            .expect("the store answers")
            .contains_key("columns"),
        "the refused list left nothing behind",
    );

    // ①b The instance's list adds words beside the shipped five: a list of
    // only its own words lands and reads back as written.
    capture(store, columns_on(&instance, "considering, doing")).await;
    assert_eq!(
        store
            .fields(&instance)
            .await
            .expect("the store answers")
            .get("columns")
            .map(String::as_str),
        Some("considering, doing"),
        "an instance list of only its own words lands",
    );

    // ② A list of its own, in its own order, is accepted and reads back as
    // written, on a project and on the instance.
    let own = "inbox, next release, this release, someday, next, now, waiting, done";
    for holder in [&board, &instance] {
        capture(store, columns_on(holder, own)).await;
        assert_eq!(
            store
                .fields(holder)
                .await
                .expect("the store answers")
                .get("columns")
                .map(String::as_str),
            Some(own),
            "the order is the holder's own",
        );
    }

    // ③ A word lands wherever it is written: one the board lists, one it does
    // not, under a project that lists none, and under no project. A named set
    // refuses nothing.
    for (thing, word) in [
        (&in_board, "this release"),
        (&in_board, "backlog"),
        (&in_plain, "this release"),
        (&in_plain, "waiting"),
        (&loose, "this release"),
        (&loose, "next"),
    ] {
        capture(store, status_on(thing, word)).await;
        assert_eq!(
            store.fields(thing).await.expect("reads")["status"],
            word,
            "{word} lands on {thing:?}",
        );
    }

    // ④ A project's own status follows the same rule one level up: under a
    // project, under none, and with a list of its own.
    let sub = EntityId("project:contract-columns-sub".into());
    add(
        store,
        NewEntity {
            parent: Some(board.clone()),
            ..NewEntity::new(sub.clone(), "Contract Columns Sub", "contract-fixture")
        },
    )
    .await;
    for (project, word) in [
        (&sub, "this release"),
        (&sub, "backlog"),
        (&plain, "this release"),
        (&board, "this release"),
        (&board, "backlog"),
    ] {
        capture(store, status_on(project, word)).await;
        assert_eq!(
            store.fields(project).await.expect("reads")["status"],
            word,
            "{word} lands on {project:?}",
        );
    }

    // ⑤ One write may carry the list and the word that list adds.
    let fresh = EntityId("project:contract-columns-fresh".into());
    add(
        store,
        NewEntity::new(fresh.clone(), "Contract Columns Fresh", "contract-fixture"),
    )
    .await;
    capture(
        store,
        state(NewFact {
            fields: [
                (
                    "columns".to_string(),
                    "considering, someday, next, now, waiting, done".to_string(),
                ),
                ("status".to_string(), "considering".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(
                fresh.clone(),
                "the board and where it stands",
                date(2026, 10, 1),
            )
        }),
    )
    .await;
    assert_eq!(
        store.fields(&fresh).await.expect("reads")["status"],
        "considering",
    );

    // ⑥ A word the instance maps is stored as written, and a shipped word
    // cannot be given another meaning. The refused write changes nothing and the
    // good write still lands after it.
    capture(store, word_on(&instance, "considering", "someday")).await;
    assert_eq!(
        store.fields(&instance).await.expect("reads")["status_word/considering"],
        "someday",
    );
    let before = store.fields(&instance).await.expect("reads");
    for shipped in crate::memory::kinds::WORK_STATUSES {
        let refused = store
            .capture(word_on(&instance, shipped, "someday"))
            .await
            .expect_err("a shipped word cannot be remapped");
        let MemoryError::RemapsShippedWord { word, value } = &refused else {
            panic!("expected RemapsShippedWord, got {refused:?}");
        };
        assert_eq!((word.as_str(), value.as_str()), (shipped, "someday"));
    }
    assert_eq!(
        store.fields(&instance).await.expect("reads"),
        before,
        "the refused mappings left the instance as it was",
    );
    // **A mapping to a word the software does not ship maps nothing**, so it is
    // refused when it is set, naming the five.
    let refused = store
        .capture(word_on(&instance, "pondering", "elsewhere"))
        .await
        .expect_err("a mapping to an unshipped word cannot land");
    let MemoryError::BreaksType {
        key, wanted, value, ..
    } = &refused
    else {
        panic!("expected BreaksType, got {refused:?}");
    };
    assert_eq!(
        (key.as_str(), value.as_str()),
        ("status_word/pondering", "elsewhere")
    );
    for shipped in crate::memory::kinds::WORK_STATUSES {
        assert!(wanted.contains(shipped), "{shipped} is named in: {wanted}");
    }
    assert_eq!(
        store.fields(&instance).await.expect("reads"),
        before,
        "the refused mapping left the instance as it was",
    );
    capture(store, word_on(&instance, "closed", "done")).await;
    assert_eq!(
        store.fields(&instance).await.expect("reads")["status_word/closed"],
        "done",
        "a good mapping still lands after the refused ones",
    );
}

pub async fn a_child_names_its_parent_and_reads_back<M: Memory>(store: &M) {
    let parent = EntityId("project:contract-monorail".into());
    let child = EntityId("project:contract-monorail-funding".into());

    let root = add(
        store,
        NewEntity::new(parent.clone(), "Contract Monorail", "contract-fixture"),
    )
    .await;
    assert_eq!(root.parent, None, "an entity under nothing is a root");

    // **A child named for its parent is a containment near miss**, and
    // rightly: `monorail-funding` beside `monorail` is exactly the shape
    // that is usually one thing filed twice. Here the two really are
    // different, so it goes over the screen the way a caller would say so —
    // read the refusal, hand its token back.
    let added = add_over_the_screen(
        store,
        NewEntity {
            parent: Some(parent.clone()),
            ..NewEntity::new(child.clone(), "Monorail Funding", "contract-fixture")
        },
    )
    .await;
    assert_eq!(added.parent.as_ref(), Some(&parent));

    let seen = read_entity(store, &child).await;
    assert_eq!(
        seen, added,
        "the listed child must be byte-identical, parent included"
    );
    assert_eq!(
        read_entity(store, &parent).await.parent,
        None,
        "…and the parent is still a root"
    );
}

/// **Two entries of a dated series under one parent are two things**, however
/// few characters their dates differ in. A different date does it; the same
/// day again is still a near-miss.
pub async fn a_dated_series_under_one_parent_is_not_a_near_miss<M: Memory>(store: &M) {
    let parent = EntityId("topic:contract-rehearsals".into());
    add(
        store,
        NewEntity::new(parent.clone(), "Contract Rehearsals", "contract-fixture"),
    )
    .await;
    let under = |handle: &str, name: &str| NewEntity {
        parent: Some(parent.clone()),
        ..NewEntity::new(EntityId(handle.into()), name, "contract-fixture")
    };

    add(
        store,
        under(
            "event:contract-rehearsal-2026-10-05",
            "Rehearsal 2026-10-05",
        ),
    )
    .await;
    add(
        store,
        under(
            "event:contract-rehearsal-2026-10-08",
            "Rehearsal 2026-10-08",
        ),
    )
    .await;

    for refused in [
        under(
            "event:contract-rehearsal-2026-10-05-final",
            "Rehearsal 2026-10-05 final",
        ),
        under("event:contract-rehearsal-2026-10-05", "Rehearsal again"),
    ] {
        let id = refused.id.clone();
        assert!(
            matches!(
                store
                    .add_entity(refused)
                    .await
                    .expect("add_entity should succeed"),
                Guarded::Blocked { .. }
            ),
            "{id} names a day that is already filed, so it stays a near-miss",
        );
    }
}

/// **Two entries of a numbered series under one parent are two things**, whatever
/// the number is: names that differ only in their digit runs are apart (rule
/// 498). **Paired with what still is a near-miss**: a difference in letters beside
/// a new number, and the same series with no
/// parent in common.
pub async fn a_numbered_series_under_one_parent_is_not_a_near_miss<M: Memory>(store: &M) {
    let parent = EntityId("topic:contract-docket".into());
    add(
        store,
        NewEntity::new(parent.clone(), "Contract Docket", "contract-fixture"),
    )
    .await;
    let under = |handle: &str, name: &str| NewEntity {
        parent: Some(parent.clone()),
        ..NewEntity::new(EntityId(handle.into()), name, "contract-fixture")
    };
    let blocked = |new: NewEntity| {
        let id = new.id.clone();
        async move {
            let answer = store
                .add_entity(new)
                .await
                .expect("add_entity should succeed");
            (id, matches!(answer, Guarded::Blocked { .. }))
        }
    };

    add(
        store,
        under(
            "event:contract-queue-card-1001-on-homer",
            "Queue: card 1001 on homer",
        ),
    )
    .await;
    // A number that is no date sets the second entry apart, and a third.
    add(
        store,
        under(
            "event:contract-queue-card-1002-on-homer",
            "Queue: card 1002 on homer",
        ),
    )
    .await;
    add(
        store,
        under(
            "event:contract-queue-card-1003-on-homer",
            "Queue: card 1003 on homer",
        ),
    )
    .await;

    for refused in [
        // A new number does not excuse a typo in the letters: the series is the
        // same only when the letters are the same.
        under(
            "event:contract-queue-card-1005-on-homr",
            "Queue: card 1005 on homr",
        ),
        // The same series with another number, under no parent, is screened.
        NewEntity::new(
            EntityId("event:contract-queue-card-1004-on-homer".into()),
            "Queue: card 1004 on homer",
            "contract-fixture",
        ),
    ] {
        let (id, was_blocked) = blocked(refused).await;
        assert!(
            was_blocked,
            "{id} is no sibling entry of a numbered series, so it stays a near-miss"
        );
    }
}

/// TEMPORARY(9.3.6) kept witness: W: children trait default.
/// **Children come back as handles, one level down.** Zooming is the whole
/// point: a parent read hands back the branch names and nothing else, so
/// the caller pays only for the branch it descends into. A grandchild is
/// not a child, and a leaf has none.
pub async fn children_are_handles_and_one_level_deep<M: Memory>(store: &M) {
    let root = EntityId("project:contract-springfield".into());
    let track = EntityId("project:contract-springfield-track".into());
    let cars = EntityId("project:contract-springfield-cars".into());
    let brakes = EntityId("project:contract-springfield-brakes".into());

    add(
        store,
        NewEntity::new(root.clone(), "Contract Springfield", "contract-fixture"),
    )
    .await;
    // Every child's handle contains its parent's, which is the containment
    // near miss doing its job — a branch named for its trunk is the shape
    // that is usually one thing filed twice. These are deliberate, so each
    // goes over the screen with the token its own refusal minted.
    for (id, name, under) in [
        (&track, "Springfield Track", &root),
        (&cars, "Springfield Cars", &root),
        (&brakes, "Springfield Brakes", &cars),
    ] {
        add_over_the_screen(
            store,
            NewEntity {
                parent: Some(under.clone()),
                ..NewEntity::new(id.clone(), name, "contract-fixture")
            },
        )
        .await;
    }

    let mut got = store
        .children(&root)
        .await
        .expect("children should succeed");
    got.sort();
    let mut want = vec![track.clone(), cars.clone()];
    want.sort();
    assert_eq!(
        got, want,
        "exactly the direct children — the grandchild is the next level's business"
    );
    assert_eq!(
        store
            .children(&cars)
            .await
            .expect("children should succeed"),
        vec![brakes.clone()],
        "the middle of the tree has children of its own"
    );
    assert_eq!(
        store
            .children(&brakes)
            .await
            .expect("children should succeed"),
        Vec::<EntityId>::new(),
        "a leaf has none, and says so with an empty list"
    );
}

/// **Editing a child does not orphan it.** Every write that rewrites a
/// whole document is a chance to drop a field nobody was thinking about,
/// and parentage is the newest and least-remembered one. A rename and a
/// prose replacement both go through here, because both rebuild the page
/// around the part they came to change.
pub async fn a_write_that_rewrites_a_child_leaves_it_where_it_was<M: Memory>(store: &M) {
    let parent = EntityId("project:contract-kwik-e".into());
    let child = EntityId("project:contract-kwik-e-squishee".into());
    add(
        store,
        NewEntity::new(parent.clone(), "Contract Kwik-E", "contract-fixture"),
    )
    .await;
    // A child named for its parent trips the containment screen; the two
    // are deliberately different, so it goes over with its own token.
    add_over_the_screen(
        store,
        NewEntity {
            parent: Some(parent.clone()),
            ..NewEntity::new(child.clone(), "Squishee Machine", "contract-fixture")
        },
    )
    .await;

    let renamed = store
        .update_entity(
            &child,
            EntityPatch {
                name: Some("Squishee Machine (the second one)".into()),
                crm: Some("card:552".into()),
                ..Default::default()
            },
        )
        .await
        .expect("update_entity should succeed")
        .written()
        .expect("the guard must not block an uncontested rename");
    assert_eq!(
        renamed.parent.as_ref(),
        Some(&parent),
        "a metadata edit rebuilds the record; the parent must survive it"
    );

    store
        .set_prose(&child, "The machine, and what it is for.", None)
        .await
        .expect("set_prose should succeed");
    assert_eq!(
        read_entity(store, &child).await.parent.as_ref(),
        Some(&parent),
        "…and so must a prose write, which rebuilds the page around it"
    );
    assert_eq!(
        store
            .children(&parent)
            .await
            .expect("children should succeed"),
        vec![child.clone()],
        "the parent still has it, which is the only place that would show"
    );
}

/// **A malformed parent is malformed, not merely unresolvable.** The two
/// refusals have different shapes and a caller branches on them
/// differently: a handle that is not a handle comes back an error, and one
/// that is a handle but resolves to nothing comes back blocked with
/// candidates. Collapsing the first into the second would answer "I don't
/// know that one" to a caller whose real problem is that it never wrote a
/// handle at all.
pub async fn a_parent_that_is_not_a_handle_is_refused_before_the_guard<M: Memory>(store: &M) {
    let child = EntityId("project:contract-bad-parent".into());
    for bad in ["Some Project", "person:", "notakind:atlas", "person:Alpha"] {
        let err = store
            .add_entity(NewEntity {
                parent: Some(EntityId(bad.into())),
                ..NewEntity::new(child.clone(), "Contract Bad Parent", "contract-fixture")
            })
            .await
            .expect_err("a parent that is not a handle is malformed, not a candidate search");
        assert!(
            matches!(err, MemoryError::InvalidSubject(_)),
            "{bad:?} must be refused as a malformed id, got {err:?}"
        );
    }
    assert!(
        !store
            .list_entities(None)
            .await
            .expect("list_entities should succeed")
            .iter()
            .any(|e| e.id == child),
        "a refused write creates nothing"
    );
}

/// **A miss is a miss, not a leaf.** Asking for the children of something
/// that does not exist is an error carrying candidates — never an empty
/// list, which a caller would read as "this thing has nothing under it".
pub async fn children_of_an_unknown_entity_is_a_miss<M: Memory>(store: &M) {
    let known = EntityId("project:contract-ghost-parent".into());
    add(
        store,
        NewEntity::new(known.clone(), "Contract Ghost Parent", "contract-fixture"),
    )
    .await;

    let typo = EntityId("project:contract-ghost-parnt".into());
    let err = store
        .children(&typo)
        .await
        .expect_err("an unknown parent must not read as childless");
    let MemoryError::UnknownEntity { nearest, .. } = &err else {
        panic!("an unknown parent is an unknown entity, got {err:?}");
    };
    assert!(
        nearest.iter().any(|m| m.handle == known),
        "the miss names what it might have meant: {nearest:?}"
    );
}

/// **A parent must already exist.** Creating an entity under a handle
/// nothing resolves is blocked with candidates — and blocked means nothing
/// is written: not the child, and certainly not the parent it named.
/// Creation is an intentional act; naming a thing is not creating it.
pub async fn an_unnamed_parent_is_refused_and_provisions_nothing<M: Memory>(store: &M) {
    let real = EntityId("project:contract-plant".into());
    let typo = EntityId("project:contract-plnt".into());
    // Named so it resembles neither the real parent nor the typo: this
    // case is about the PARENT gate, and a child that tripped the screen on
    // its own handle first would report a block about itself.
    let child = EntityId("project:contract-shift-rota".into());
    add(
        store,
        NewEntity::new(real.clone(), "Contract Plant", "contract-fixture"),
    )
    .await;

    let blocked = store
        .add_entity(NewEntity {
            parent: Some(typo.clone()),
            ..NewEntity::new(child.clone(), "Shift Rota", "contract-fixture")
        })
        .await
        .expect("an unresolvable parent is an answer, not a failure");
    let Guarded::Blocked {
        attempted,
        candidates,
    } = blocked
    else {
        panic!("a parent that does not exist must block");
    };
    assert_eq!(
        attempted, typo,
        "the block is about the parent, so that is the handle it reports"
    );
    assert!(
        candidates.iter().any(|c| c.handle == real),
        "the answer names what it might have meant: {candidates:?}"
    );

    // **The token that clears a name collision must not conjure a parent.**
    // This is the token for exactly the refusal above — correctly derived,
    // not invented — and this gate still refuses it, because a write that
    // NAMES an entity has no override to offer.
    let held = guard::override_token(&attempted, &candidates);
    assert!(
        matches!(
            store
                .add_entity(NewEntity {
                    parent: Some(typo.clone()),
                    override_token: Some(held),
                    ..NewEntity::new(child.clone(), "Shift Rota", "contract-fixture")
                })
                .await
                .expect("an unresolvable parent is an answer, not a failure"),
            Guarded::Blocked { .. }
        ),
        "no token creates a parent: naming a thing is not creating it"
    );

    let known = store
        .list_entities(None)
        .await
        .expect("list_entities should succeed");
    assert!(
        !known.iter().any(|e| e.id == child || e.id == typo),
        "a blocked write creates neither the child nor the parent it named"
    );
}

/// **Nothing is its own parent.** Refused in the house shape — a blocked
/// result naming the offender, not a bare error — and never overridable,
/// because there is no honest "I checked, they're different" answer when
/// both handles are the same one.
pub async fn nothing_may_be_its_own_parent<M: Memory>(store: &M) {
    let ouroboros = EntityId("project:contract-ouroboros".into());
    let blocked = store
        .add_entity(NewEntity {
            parent: Some(ouroboros.clone()),
            ..NewEntity::new(ouroboros.clone(), "Contract Ouroboros", "contract-fixture")
        })
        .await
        .expect("a self-parenting write is an answer, not a failure");
    let Guarded::Blocked {
        attempted,
        candidates,
    } = blocked
    else {
        panic!("an entity naming itself as its parent must block");
    };
    assert!(
        candidates
            .iter()
            .any(|c| c.handle == ouroboros && c.reason == guard::MatchReason::SelfParent),
        "the answer says WHICH refusal this is, or it reads as an unknown handle: {candidates:?}"
    );

    // The token derived from this very refusal, handed back. It changes
    // nothing, because there is no honest "I checked, they're different"
    // answer when both handles are the same one.
    let held = guard::override_token(&attempted, &candidates);
    assert!(
        matches!(
            store
                .add_entity(NewEntity {
                    parent: Some(ouroboros.clone()),
                    override_token: Some(held),
                    ..NewEntity::new(ouroboros.clone(), "Contract Ouroboros", "contract-fixture")
                })
                .await
                .expect("a self-parenting write is an answer, not a failure"),
            Guarded::Blocked { .. }
        ),
        "self-parenting is never overridable"
    );
    assert!(
        !store
            .list_entities(None)
            .await
            .expect("list_entities should succeed")
            .iter()
            .any(|e| e.id == ouroboros),
        "a blocked write writes nothing at all"
    );
}

pub async fn prose_is_replaced_whole_and_reads_back<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-epsilon".into());
    add(
        store,
        NewEntity::new(bot.clone(), "Contract Epsilon", "contract-fixture"),
    )
    .await;
    let fact = capture(
        store,
        NewFact::about(bot.clone(), "answers before noon", date(2026, 7, 25)),
    )
    .await;

    let charter = "Keeps the schedule.\n\nHard line: never writes to the ledger.";
    let stored = store
        .set_prose(&bot, charter, None)
        .await
        .expect("set_prose ok");
    assert_eq!(stored, charter, "the verb returns what a read will return");
    let scanned = store
        .scan_entity(&bot)
        .await
        .expect("scan_entity ok")
        .expect("an entity that exists has a doc");
    assert_eq!(scanned.prose, charter, "the read path returns it");

    // Replaced, never appended: a charter is what is so now, not a trail.
    let rewritten = "Keeps the schedule. Nothing else.";
    store
        .set_prose(&bot, rewritten, None)
        .await
        .expect("set_prose ok");
    let scanned = store
        .scan_entity(&bot)
        .await
        .expect("scan_entity ok")
        .expect("an entity that exists has a doc");
    assert_eq!(scanned.prose, rewritten);
    assert!(
        !scanned.prose.contains("ledger"),
        "the old prose is gone, not buried under the new: {}",
        scanned.prose
    );

    // …and the facts sharing the page are untouched by any of it.
    let facts = store.recall(&bot).await.expect("recall ok");
    assert!(
        facts
            .iter()
            .any(|f| f.id == fact.id && f.content == "answers before noon"),
        "a prose write must not disturb the facts beside it: {facts:?}"
    );

    // An empty charter is not a charter.
    assert!(
        store.set_prose(&bot, "   ", None).await.is_err(),
        "blank prose is refused rather than silently clearing the page"
    );

    // **And prose that would forge a document's own structure is refused by
    // EVERY store, not only the one that would be corrupted by it.** A
    // charter carrying the fact-table header moves the boundary between
    // prose and facts, and every fact below it stops being read as a fact.
    // Held here rather than in one adapter's own tests because a fake that
    // waves it through is how a green suite ships a store-corrupting write.
    for forged in [
        format!("a charter\n\n{FACTS_HEADER}\n\n| id | subject |"),
        FACTS_HEADER.to_string(),
        format!("   {FACTS_HEADER}   "),
    ] {
        let err = store
            .set_prose(&bot, &forged, None)
            .await
            .expect_err("prose carrying a reserved line must be refused");
        assert!(
            matches!(err, MemoryError::InvalidEntity(_)),
            "expected a refusal naming the prose, got {err:?} for {forged:?}"
        );
    }
    // …and the charter that was there is untouched by any refusal.
    let scanned = store
        .scan_entity(&bot)
        .await
        .expect("scan_entity ok")
        .expect("an entity that exists has a doc");
    assert_eq!(scanned.prose, rewritten, "a refused write changes nothing");

    // The words on their own, not on a line of their own, are just words.
    let mentioning = "the facts table is at the bottom of this page";
    assert_eq!(
        store
            .set_prose(&bot, mentioning, None)
            .await
            .expect("ordinary prose"),
        mentioning,
        "a sentence that merely mentions facts is prose"
    );

    // And a handle that names nothing is a miss — never a doc conjured to
    // hold the prose, the same rule every other verb here follows.
    let ghost = EntityId("bot:contract-ghost-bot".into());
    let err = store
        .set_prose(&ghost, "a charter for nobody", None)
        .await
        .expect_err("an unknown entity must miss");
    assert!(
        matches!(err, MemoryError::UnknownEntity { .. }),
        "expected an entity miss, got {err:?}"
    );
    assert!(
        !store
            .list_entities(None)
            .await
            .expect("list")
            .iter()
            .any(|e| e.id == ghost),
        "nothing was created along the way"
    );
}

/// `list_entities(kind)` narrows to one kind and never leaks another's.
pub async fn list_entities_filters_by_kind<M: Memory>(store: &M) {
    let place = EntityId("place:contract-daredevil-gorge".into());
    let topic = EntityId("topic:contract-widgets".into());
    add(
        store,
        NewEntity::new(place.clone(), "Daredevil Gorge", "user-named"),
    )
    .await;
    add(
        store,
        NewEntity::new(topic.clone(), "Widgets", "user-named"),
    )
    .await;

    let places = store
        .list_entities(Some(EntityKind::PLACE))
        .await
        .expect("list places");
    assert!(places.iter().all(|e| e.kind == EntityKind::PLACE));
    assert!(places.iter().any(|e| e.id == place));
    assert!(
        !places.iter().any(|e| e.id == topic),
        "a topic must not appear in the place listing"
    );
}

/// An entity's metadata edits in place; the handle is untouched.
pub async fn update_entity_edits_metadata_in_place<M: Memory>(store: &M) {
    let id = EntityId("thing:contract-red-bike".into());
    add(store, NewEntity::new(id.clone(), "Red Bike", "user-named")).await;

    let updated = store
        .update_entity(
            &id,
            EntityPatch {
                name: Some("Red Bike (the gravel one)".into()),
                crm: Some("card:551".into()),
                ..Default::default()
            },
        )
        .await
        .expect("update_entity should succeed")
        .written()
        .expect("the guard must not block an uncontested rename");
    assert_eq!(updated.id, id, "the handle is immutable");
    assert_eq!(
        updated.source, "user-named",
        "an omitted field is left alone"
    );

    let seen = read_entity(store, &id).await;
    assert_eq!(seen.name, "Red Bike (the gravel one)");
    assert_eq!(seen.crm.as_deref(), Some("card:551"));
}

/// Renaming an entity onto a name the index already holds is screened by the
/// same guard that screens creation. Otherwise the guard is trivially
/// side-steppable: create under a throwaway name, then rename onto the
/// collision — and two people wear one name with no confirmation asked.
pub async fn update_entity_screens_a_colliding_rename<M: Memory>(store: &M) {
    let first = EntityId::person("person:contract-renamed-onto");
    let second = EntityId::person("person:contract-renamer");
    add(
        store,
        NewEntity::new(first.clone(), "Renamed Onto", "user-named"),
    )
    .await;
    add(
        store,
        NewEntity::new(second.clone(), "Renamer", "user-named"),
    )
    .await;

    let outcome = store
        .update_entity(
            &second,
            EntityPatch {
                name: Some("Renamed Onto".into()),
                ..Default::default()
            },
        )
        .await
        .expect("the call itself succeeds; the guard answers in the result");
    let Guarded::Blocked {
        attempted,
        candidates,
    } = outcome
    else {
        panic!("a rename onto an existing name must be blocked");
    };
    assert!(
        candidates.iter().any(|m| m.handle == first),
        "the guard must name the entity already wearing it: {candidates:?}"
    );
    let token = guard::override_token(&attempted, &candidates);

    let entities = store.list_entities(None).await.expect("list");
    let wearing_the_name: Vec<&EntityId> = entities
        .iter()
        .filter(|e| e.name == "Renamed Onto")
        .map(|e| &e.id)
        .collect();
    assert_eq!(
        wearing_the_name,
        vec![&first],
        "an unconfirmed rename onto an existing name must not land"
    );

    // A token nobody minted must not resolve it, or the mechanism is a
    // boolean with more ceremony.
    assert!(
        matches!(
            store
                .update_entity(
                    &second,
                    EntityPatch {
                        name: Some("Renamed Onto".into()),
                        override_token: Some("0000000000000000".into()),
                        ..Default::default()
                    },
                )
                .await
                .expect("the call itself succeeds; the guard answers in the result"),
            Guarded::Blocked { .. }
        ),
        "a token this refusal did not mint resolves nothing"
    );

    // The token this refusal minted clears a rename, exactly as it clears a
    // creation — one mechanism over both gates.
    let forced = store
        .update_entity(
            &second,
            EntityPatch {
                name: Some("Renamed Onto".into()),
                override_token: Some(token),
                ..Default::default()
            },
        )
        .await
        .expect("update should succeed")
        .written()
        .expect("the refusal's own token resolves the rename");
    assert_eq!(forced.name, "Renamed Onto");
    assert_eq!(forced.id, second, "the handle is untouched by a rename");
}

/// A rename is screened on the **name** channel only. An entity whose handle
/// is a near-slug of another's — a collision already adjudicated when it was
/// created — must still be freely renamable: re-screening the immutable
/// handle turned that one decision into a permanent block on the name field.
pub async fn update_entity_does_not_re_screen_the_handle<M: Memory>(store: &M) {
    let settled = EntityId::person("person:contract-nearslug");
    let neighbour = EntityId::person("person:contract-nearslugg");
    add(store, NewEntity::new(settled, "Nearslug One", "user-named")).await;
    // The near-slug the guard reported, judged different at creation — made
    // the way a caller really makes one, over the refusal's own token.
    add_over_the_screen(
        store,
        NewEntity::new(neighbour.clone(), "Quite Another Two", "user-named"),
    )
    .await;

    let renamed = store
        .update_entity(
            &neighbour,
            EntityPatch {
                name: Some("Quite Another Three".into()),
                ..Default::default()
            },
        )
        .await
        .expect("update_entity should succeed")
        .written()
        .expect("a near-slug settled at creation must not block a later name edit");
    assert_eq!(renamed.name, "Quite Another Three");
}

/// **A creation refused on the name alone is lifted by the token and a
/// reason** (rule 498). The same name under another kind, and a name that
/// holds another, are often two real things, so the caller may insist, and
/// insisting means saying why. A refusal on the spelling alone keeps the token.
pub async fn a_creation_refused_on_the_name_alone_needs_a_reason_beside_the_token<M: Memory>(
    store: &M,
) {
    let held = EntityId::person("person:contract-x");
    add(
        store,
        NewEntity::new(held.clone(), "Contract X", "user-named"),
    )
    .await;

    // The same name under another kind.
    let other_kind = NewEntity::new(
        EntityId("place:contract-x".into()),
        "Contract X",
        "user-named",
    );
    let Guarded::Blocked {
        attempted,
        candidates,
    } = store
        .add_entity(other_kind.clone())
        .await
        .expect("the call itself succeeds; the guard answers in the result")
    else {
        panic!("the same name under another kind must be refused");
    };
    assert!(
        candidates
            .iter()
            .any(|m| m.handle == held && m.reason == guard::MatchReason::SameNameOtherKind),
        "{candidates:?}"
    );
    let token = guard::override_token(&attempted, &candidates);
    for reason in [None, Some(""), Some("  ")] {
        assert!(
            matches!(
                store
                    .add_entity(NewEntity {
                        override_token: Some(token.clone()),
                        override_reason: reason.map(str::to_string),
                        ..other_kind.clone()
                    })
                    .await
                    .expect("the call itself succeeds; the guard answers in the result"),
                Guarded::Blocked { .. }
            ),
            "the token with the reason {reason:?} lifts a refusal on the name alone"
        );
    }
    assert!(
        matches!(
            store
                .add_entity(NewEntity {
                    override_reason: Some("a place, not a project".into()),
                    ..other_kind.clone()
                })
                .await
                .expect("the call itself succeeds; the guard answers in the result"),
            Guarded::Blocked { .. }
        ),
        "a reason without the token lifts nothing"
    );
    store
        .add_entity(NewEntity {
            override_token: Some(token),
            override_reason: Some("a place, not a project".into()),
            ..other_kind
        })
        .await
        .expect("add_entity should succeed")
        .written()
        .expect("the token and a reason lift a refusal on the name alone");
}

/// **A rename and a relabel refused on the name alone take the same reason a
/// creation does** (rule 498): the token alone is refused again, and the token
/// with a reason lands.
pub async fn a_rename_and_a_relabel_refused_on_the_name_alone_need_a_reason_beside_the_token<
    M: Memory,
>(
    store: &M,
) {
    let held = EntityId::person("person:contract-zzz");
    add(
        store,
        NewEntity::new(held.clone(), "Contract Zzz", "user-named"),
    )
    .await;

    // A rename onto a handle whose slug another kind's name spells out.
    let moving = EntityId("place:north-haverbook".into());
    add(
        store,
        NewEntity::new(moving.clone(), "North Haverbook", "user-named"),
    )
    .await;
    let to = EntityId("place:contract-zzz".into());
    let Guarded::Blocked {
        attempted,
        candidates,
    } = store
        .rename_entity(
            &moving,
            &to,
            None,
            date(2026, 9, 1),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("the call itself succeeds; the guard answers in the result")
    else {
        panic!("a rename onto a name another kind wears must be refused");
    };
    assert!(
        candidates
            .iter()
            .any(|m| m.handle == held && m.reason == guard::MatchReason::SameNameOtherKind),
        "{candidates:?}"
    );
    let token = guard::override_token(&attempted, &candidates);
    assert!(
        matches!(
            store
                .rename_entity(
                    &moving,
                    &to,
                    None,
                    date(2026, 9, 1),
                    crate::memory::Override::new(Some(&token), Some(" ")),
                    None
                )
                .await
                .expect("the call itself succeeds; the guard answers in the result"),
            Guarded::Blocked { .. }
        ),
        "the token alone lifts a rename refused on the name alone"
    );
    let renamed = store
        .rename_entity(
            &moving,
            &to,
            None,
            date(2026, 9, 1),
            crate::memory::Override::new(Some(&token), Some("a place, not a person")),
            None,
        )
        .await
        .expect("rename should succeed")
        .written()
        .expect("the token and a reason lift a rename refused on the name alone");
    assert_eq!(renamed.id, to);

    // A move that keeps the handle is never screened for resemblance: the thing
    // still resembles the person it was kept apart from, and it moves freely.
    let moved = store
        .rename_entity(
            &to,
            &to,
            Some(held.clone()),
            date(2026, 9, 2),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("rename should succeed")
        .written()
        .expect("a reparent that keeps the handle is not screened for resemblance");
    assert_eq!(moved.parent, Some(held.clone()));

    // A relabel onto a name another kind wears.
    let relabelled = EntityId("place:gorge-spot".into());
    add(
        store,
        NewEntity::new(relabelled.clone(), "Gorge Spot", "user-named"),
    )
    .await;
    let patch = |token: Option<&str>, reason: Option<&str>| EntityPatch {
        name: Some("Contract Zzz".into()),
        override_token: token.map(str::to_string),
        override_reason: reason.map(str::to_string),
        ..Default::default()
    };
    let Guarded::Blocked {
        attempted,
        candidates,
    } = store
        .update_entity(&relabelled, patch(None, None))
        .await
        .expect("the call itself succeeds; the guard answers in the result")
    else {
        panic!("a name another kind wears must be refused");
    };
    let token = guard::override_token(&attempted, &candidates);
    assert!(
        matches!(
            store
                .update_entity(&relabelled, patch(Some(&token), None))
                .await
                .expect("the call itself succeeds; the guard answers in the result"),
            Guarded::Blocked { .. }
        ),
        "the token alone lifts a relabel refused on the name alone"
    );
    let relabelled = store
        .update_entity(
            &relabelled,
            patch(Some(&token), Some("sold under one sign")),
        )
        .await
        .expect("update should succeed")
        .written()
        .expect("the token and a reason lift a relabel refused on the name alone");
    assert_eq!(relabelled.name, "Contract Zzz");
}

/// Editing metadata that isn't the name is never screened — an entity's own
/// name must not trip the guard against itself.
///
/// An alias is a name: claiming one that another entity already answers
/// to is the same collision a rename is, so it must face the same gate,
/// even on a patch that renames nothing — otherwise search would index
/// two entities answering to one word.
pub async fn update_entity_screens_a_colliding_alias<M: Memory>(store: &M) {
    let owner = EntityId::person("person:contract-alias-owner");
    add(
        store,
        NewEntity::new(owner.clone(), "Contract Alias Owner", "user-named"),
    )
    .await;
    let borrower = EntityId::person("person:contract-alias-borrower");
    add(
        store,
        NewEntity::new(borrower.clone(), "Contract Alias Borrower", "user-named"),
    )
    .await;

    let outcome = store
        .update_entity(
            &borrower,
            EntityPatch {
                aliases: Some(vec!["Contract Alias Owner".into()]),
                ..Default::default()
            },
        )
        .await
        .expect("the call itself succeeds; the guard answers in the result");
    let Guarded::Blocked {
        attempted,
        candidates,
    } = outcome
    else {
        panic!("an alias onto a name another entity wears must be blocked");
    };
    assert!(
        candidates.iter().any(|m| m.handle == owner),
        "the guard must name the entity already wearing it: {candidates:?}"
    );
    let token = guard::override_token(&attempted, &candidates);
    assert!(
        store
            .list_entities(None)
            .await
            .expect("list")
            .iter()
            .filter(|e| e.id == borrower)
            .all(|e| e.aliases.is_empty()),
        "a blocked alias write lands nothing"
    );

    // The same mechanism that clears a rename clears this: names are not
    // unique, and two entities may legitimately answer to one word.
    let forced = store
        .update_entity(
            &borrower,
            EntityPatch {
                aliases: Some(vec!["Contract Alias Owner".into()]),
                override_token: Some(token),
                ..Default::default()
            },
        )
        .await
        .expect("update should succeed")
        .written()
        .expect("the refusal's own token resolves the collision");
    assert_eq!(forced.aliases, vec!["Contract Alias Owner".to_string()]);
}

/// An alias the entity **already wears** is not a new claim, so re-sending it
/// is not a collision with itself. Without this, every later patch to an
/// entity's alias set comes back blocked by the entity's own name.
pub async fn update_entity_is_not_blocked_by_its_own_labels<M: Memory>(store: &M) {
    let id = EntityId("org:contract-self-labelled".into());
    add(
        store,
        NewEntity {
            aliases: vec!["Contract Self Nickname".into()],
            ..NewEntity::new(id.clone(), "Contract Self-Labelled", "user-named")
        },
    )
    .await;

    let again = store
        .update_entity(
            &id,
            EntityPatch {
                name: Some("Contract Self-Labelled".into()),
                aliases: Some(vec!["Contract Self Nickname".into()]),
                crm: Some("card:552".into()),
                ..Default::default()
            },
        )
        .await
        .expect("update should succeed")
        .written()
        .expect("an entity is never a candidate for its own labels");
    assert_eq!(again.crm.as_deref(), Some("card:552"));
    assert_eq!(again.aliases, vec!["Contract Self Nickname".to_string()]);
}

/// **Only a change of LABEL is screened.** source, crm and boot say nothing
/// about what a thing is called, so they can introduce no collision — and a
/// gate that fired on them would make an already-settled duplicate name
/// permanently uneditable in every other field.
pub async fn update_entity_without_a_rename_is_not_screened<M: Memory>(store: &M) {
    let first = EntityId("org:contract-unscreened".into());
    add(
        store,
        NewEntity::new(first.clone(), "Unscreened Org", "user-named"),
    )
    .await;
    // A second entity that legitimately shares the name — settled once, at
    // creation, over that refusal's own token. That settlement must not be
    // re-litigated by a patch that touches no label at all.
    let twin = EntityId("org:contract-unscreened-twin".into());
    add_over_the_screen(
        store,
        NewEntity::new(twin.clone(), "Unscreened Org", "user-named"),
    )
    .await;

    let metadata_only = store
        .update_entity(
            &twin,
            EntityPatch {
                source: Some("crm-card".into()),
                ..Default::default()
            },
        )
        .await
        .expect("update should succeed")
        .written()
        .expect("a patch that renames nothing is not a rename");
    assert_eq!(metadata_only.source, "crm-card");
    assert_eq!(
        metadata_only.name, "Unscreened Org",
        "and it left the name alone"
    );
}

/// Updating an entity that doesn't exist errors with the nearest candidates
/// — it never quietly creates one.
pub async fn update_entity_unknown_handle_never_creates<M: Memory>(store: &M) {
    // The near miss the error has to name is this case's own to provision.
    ensure(store, &EntityId("thing:contract-red-bike".into())).await;
    let ghost = EntityId("thing:contract-red-bikee".into());
    let err = store
        .update_entity(
            &ghost,
            EntityPatch {
                name: Some("nope".into()),
                ..Default::default()
            },
        )
        .await
        .expect_err("an unknown handle must error");
    let MemoryError::UnknownEntity { nearest, .. } = &err else {
        panic!("expected UnknownEntity, got {err:?}");
    };
    assert!(
        nearest
            .iter()
            .any(|m| m.handle.slug() == "contract-red-bike"),
        "the error must name the near miss: {nearest:?}"
    );
    assert!(
        store
            .list_entities(None)
            .await
            .expect("list")
            .iter()
            .all(|e| e.id != ghost),
        "a failed update must not have created the entity"
    );
}

// --- addresses and update ------------------------------------------------

/// Every fact read back carries its global address, and that address is
/// exactly what `update_fact` accepts — the pairing that makes facts
/// editable at all.
pub async fn facts_carry_a_usable_address<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-addressable");
    let captured = capture(
        store,
        NewFact::about(subject.clone(), "address me", date(2026, 7, 24)),
    )
    .await;
    let seen = read_back(store, &subject, &captured.id).await;
    let address = seen.address();
    assert_eq!(
        address.home, subject,
        "a fact's home is the doc it lives in"
    );
    assert_eq!(
        FactAddress::parse(&address.to_string()).expect("the address must round-trip"),
        address
    );

    let updated = edit(
        store,
        &address,
        FactPatch {
            content: Some("addressed and edited".into()),
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(updated.content, "addressed and edited");
}

/// An edit rewrites the row in place — fix-the-source — and the read path
/// shows the new truth with no second copy left beside it.
pub async fn update_fact_edits_in_place<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-editable");
    let captured = capture(
        store,
        NewFact::about(subject.clone(), "works at the old place", date(2026, 7, 1)),
    )
    .await;
    edit(
        store,
        &captured.address(),
        FactPatch {
            content: Some("works at the new place".into()),
            details: Some("changed jobs in July".into()),
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;

    let facts = store.recall(&subject).await.expect("recall");
    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(seen.content, "works at the new place");
    assert_eq!(seen.details.as_deref(), Some("changed jobs in July"));
    assert_eq!(
        facts.iter().filter(|f| f.id == captured.id).count(),
        1,
        "an edit rewrites the row; it never appends a second one"
    );
    assert!(
        !facts.iter().any(|f| f.content == "works at the old place"),
        "the old claim must be gone, not left beside the new one"
    );
}

/// How many times a claim has been written: its revision, as `recall` serves it.
async fn writes_of_claim<M: Memory>(store: &M, address: &FactAddress) -> usize {
    store
        .claim_history(address)
        .await
        .expect("claim_history should succeed")
        .len()
}

/// **An edit made against a revision the claim has moved past is refused,
/// and nothing is written.**
///
/// Two sessions read a claim at revision 1. The first edits against 1 and
/// lands. The second edits against 1 too, and the claim is at revision 2 by
/// then: it is refused with both numbers, the claim holds the first edit, and
/// its history gained no write. **Both halves are one case** — a store that
/// refused every edit that named a revision would satisfy the second half
/// alone, and one that ignored the number would satisfy the first.
///
/// An edit naming the revision the claim is at lands, and one naming none
/// lands as it always did.
pub async fn an_edit_against_a_stale_revision_is_refused_and_writes_nothing<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-moved-on-claim");
    let captured = capture(
        store,
        NewFact::about(subject.clone(), "works at the old place", date(2026, 7, 1)),
    )
    .await;
    let address = captured.address();
    assert_eq!(
        writes_of_claim(store, &address).await,
        1,
        "a claim written once is revision 1"
    );

    // The first session lands.
    edit(
        store,
        &address,
        FactPatch {
            content: Some("works at the second place".into()),
            provenance: Some(Provenance::Inference),
            expected_revision: Some(1),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(writes_of_claim(store, &address).await, 2);

    // The second session read the same revision and is refused.
    let refused = store
        .update_fact(
            &address,
            FactPatch {
                content: Some("works at the third place".into()),
                provenance: Some(Provenance::Inference),
                expected_revision: Some(1),
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    match refused {
        Err(MemoryError::StaleRevision {
            expected, current, ..
        }) => {
            assert_eq!(expected, 1);
            assert_eq!(current, 2);
        }
        other => panic!("an edit against revision 1 of a claim at revision 2 was {other:?}"),
    }
    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(
        seen.content, "works at the second place",
        "the claim must hold the first edit"
    );
    assert_eq!(
        writes_of_claim(store, &address).await,
        2,
        "a refused edit appends no write"
    );

    // The revision now current lands.
    edit(
        store,
        &address,
        FactPatch {
            content: Some("works at the third place".into()),
            provenance: Some(Provenance::Inference),
            expected_revision: Some(2),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(writes_of_claim(store, &address).await, 3);

    // Naming none lands as it always did.
    edit(
        store,
        &address,
        FactPatch {
            content: Some("works at the fourth place".into()),
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(writes_of_claim(store, &address).await, 4);
    assert_eq!(
        read_back(store, &subject, &captured.id).await.content,
        "works at the fourth place"
    );
}

/// **A text edit lands on the text it read, and is refused when the claim
/// moved between the read and the write.**
///
/// The edit is applied above the store to the claim's newest text and written
/// as an ordinary edit carrying the revision it read, so the store's own check
/// decides whether the text it was applied to is still the claim's. Two readers
/// read the same revision: the first lands, and the second is refused with
/// nothing written, though its find would still match.
///
/// **The text is asserted whole**, so a store that wrote anything but the read
/// text with the one change fails.
pub async fn a_text_edit_lands_on_the_text_it_read_and_is_refused_when_the_claim_moved<
    M: Memory,
>(
    store: &M,
) {
    use super::super::super::text_edit::{TextEdit, TextField};
    async fn read_text_edit<M: Memory>(
        store: &M,
        address: &FactAddress,
        edit: &TextEdit,
        expected: Option<usize>,
    ) -> Result<super::super::super::text_edit::TextRead, MemoryError> {
        let chain = store.claim_history(address).await?;
        super::super::super::text_edit::read_text_edit(&chain, address, edit, expected)
    }
    let subject = EntityId::person("person:contract-partial-edit");
    let mut new = NewFact::about(subject.clone(), "a claim", date(2026, 7, 1));
    new.details = Some("one fish\n\ntwo fish\n\nred fish, blue fish".to_string());
    let captured = capture(store, new).await;
    let address = captured.address();
    let edit = |find: &str, replace: &str| TextEdit {
        field: TextField::Details,
        find: find.into(),
        replace: replace.into(),
    };

    // Both readers read revision 1.
    let first = read_text_edit(store, &address, &edit("two fish", "2 fish"), None)
        .await
        .expect("a unique find");
    let second = read_text_edit(store, &address, &edit("red fish", "RED fish"), None)
        .await
        .expect("a unique find");
    assert_eq!(first.revision, 1);
    assert_eq!(second.revision, 1);
    assert_eq!(first.text, "one fish\n\n2 fish\n\nred fish, blue fish");

    edit_with(store, &address, first.text.clone(), first.revision).await;
    assert_eq!(
        read_back(store, &subject, &captured.id).await.details,
        Some("one fish\n\n2 fish\n\nred fish, blue fish".to_string()),
        "the first edit lands and every other byte of the details is unchanged"
    );

    // The second reader's find still matches, and its write is refused.
    let refused = store
        .update_fact(
            &address,
            FactPatch {
                details: Some(second.text.clone()),
                expected_revision: Some(second.revision),
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    assert!(
        matches!(
            refused,
            Err(MemoryError::StaleRevision {
                expected: 1,
                current: 2,
                ..
            })
        ),
        "an edit applied to a text the claim has moved past was {refused:?}"
    );
    assert_eq!(
        read_back(store, &subject, &captured.id).await.details,
        Some("one fish\n\n2 fish\n\nred fish, blue fish".to_string()),
        "the refused edit wrote nothing"
    );

    // Read again, the second edit applies to the text that is there now.
    let again = read_text_edit(store, &address, &edit("red fish", "RED fish"), None)
        .await
        .expect("a unique find");
    assert_eq!(again.revision, 2);
    edit_with(store, &address, again.text, again.revision).await;
    assert_eq!(
        read_back(store, &subject, &captured.id).await.details,
        Some("one fish\n\n2 fish\n\nRED fish, blue fish".to_string())
    );

    // A caller's own expected revision that is not the claim's is refused
    // before the text is looked at.
    let stale = read_text_edit(store, &address, &edit("nothing here", "x"), Some(1)).await;
    assert!(
        matches!(stale, Err(MemoryError::StaleRevision { .. })),
        "a stale expected revision answers first: {stale:?}"
    );
    // A find that matches twice is refused naming the count, and nothing moves.
    let twice = read_text_edit(store, &address, &edit("fish", "cat"), None).await;
    assert!(
        matches!(twice, Err(MemoryError::TextEditMatches { found: 4, .. })),
        "{twice:?}"
    );
    assert_eq!(writes_of_claim(store, &address).await, 3);
}

/// **A store handed a find and replace that nothing applied refuses it and
/// writes nothing.** The mention layer applies the edit and clears the field
/// before the patch goes down; a store that still holds one was reached without
/// that layer, and writing the claim with the change silently left out would
/// read as a success.
pub async fn a_store_refuses_a_text_edit_nothing_applied<M: Memory>(store: &M) {
    use super::super::super::text_edit::{TextEdit, TextField};
    let subject = EntityId::person("person:contract-unapplied-edit");
    let mut new = NewFact::about(subject.clone(), "a claim", date(2026, 10, 12));
    new.details = Some("a typo here".to_string());
    let captured = capture(store, new).await;
    let refused = store
        .update_fact(
            &captured.address(),
            FactPatch {
                text_edit: Some(TextEdit {
                    field: TextField::Details,
                    find: "typo".into(),
                    replace: "fix".into(),
                }),
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    assert!(
        matches!(refused, Err(MemoryError::InvalidFact(_))),
        "an edit nothing applied was {refused:?}"
    );
    assert_eq!(
        read_back(store, &subject, &captured.id).await.details,
        Some("a typo here".to_string()),
        "the refused edit wrote something"
    );
    assert_eq!(writes_of_claim(store, &captured.address()).await, 1);
}

/// Write `text` as the claim's details, against the revision it was read at.
async fn edit_with<M: Memory>(store: &M, address: &FactAddress, text: String, revision: usize) {
    edit(
        store,
        address,
        FactPatch {
            details: Some(text),
            expected_revision: Some(revision),
            ..Default::default()
        },
    )
    .await;
}

/// **An edit can carry a new day, and one that names none leaves the
/// record's day alone.**
///
/// A record rewritten later keeps the day of the claim it replaces unless
/// the caller names a new one — otherwise a correction made months after
/// the original claim reads back as if it were true on the original day
/// forever, with no way for a caller to say when the correction itself
/// happened.
///
/// **Both halves.** A day given is the day carried, and no day given is
/// still the day the claim was captured under — without the second, a
/// build that always overwrote the day with the one supplied (or that
/// silently dropped the field) would satisfy the first alone.
pub async fn an_edit_can_carry_a_new_day_and_omitted_leaves_it_alone<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-redated");
    let captured = capture(
        store,
        NewFact::about(
            subject.clone(),
            "the club meets on Tuesdays",
            date(2026, 7, 1),
        ),
    )
    .await;
    assert_eq!(captured.recorded_at, date(2026, 7, 1));

    let redated = edit(
        store,
        &captured.address(),
        FactPatch {
            content: Some("the club meets on Wednesdays".into()),
            recorded_at: Some(date(2026, 8, 15)),
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        redated.recorded_at,
        date(2026, 8, 15),
        "a correction given a day must carry that day, not the day of the claim it replaces"
    );

    let untouched = edit(
        store,
        &redated.address(),
        FactPatch {
            content: Some("the club meets on Thursdays".into()),
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        untouched.recorded_at,
        date(2026, 8, 15),
        "an edit naming no day must leave the record's existing day alone"
    );
}

/// **A refutation is an ordinary content edit**, not a status. It rewrites
/// the row in place to state the negative truth, keeps its id, and stays
/// `active` — because "does NOT play the theremin" IS the current truth
/// about this entity, and the reader must find it on a plain default read.
///
/// The alternative — a `negated` flag beside the disproved claim — is the
/// "was wrong, see flag" shape: it leaves two versions on the page for the
/// reader to adjudicate, and hides the correction from every default
/// search, which is precisely where it is needed.
pub async fn a_refutation_is_an_ordinary_content_edit<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-refutable");
    let captured = capture(
        store,
        NewFact::about(
            subject.clone(),
            "a close contact of the user",
            date(2026, 7, 1),
        ),
    )
    .await;
    let refuted = edit(
        store,
        &captured.address(),
        FactPatch {
            content: Some("NOT a close contact — do not re-infer closeness".into()),
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        refuted.id, captured.id,
        "the row is rewritten, not replaced"
    );

    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(
        seen.status,
        FactStatus::Active,
        "the negative truth is the truth"
    );
    assert!(seen.content.starts_with("NOT a close contact"));

    let facts = store.recall(&subject).await.expect("recall");
    assert!(
        !facts
            .iter()
            .any(|f| f.content == "a close contact of the user"),
        "the refuted claim is gone from the page, not flagged beside it: {facts:?}"
    );
}

/// Promotion to testimony is gated on the user's explicit confirmation —
/// and a refused promotion leaves the fact exactly as it was.
pub async fn promotion_to_testimony_needs_confirmation<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-promotable");
    let captured = capture(
        store,
        NewFact::about(subject.clone(), "prefers mornings", date(2026, 7, 1)),
    )
    .await;
    assert_eq!(captured.provenance, Provenance::Inference);

    let err = store
        .update_fact(
            &captured.address(),
            FactPatch {
                provenance: Some(Provenance::Testimony),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("an unconfirmed promotion must be refused");
    assert!(
        matches!(err, MemoryError::UnconfirmedPromotion),
        "expected UnconfirmedPromotion, got {err:?}"
    );
    assert_eq!(
        read_back(store, &subject, &captured.id).await.provenance,
        Provenance::Inference,
        "a refused promotion must leave the fact untouched"
    );

    let promoted = edit(
        store,
        &captured.address(),
        FactPatch {
            provenance: Some(Provenance::Testimony),
            confirmed_by_user: true,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(promoted.provenance, Provenance::Testimony);
    assert_eq!(
        read_back(store, &subject, &captured.id).await.provenance,
        Provenance::Testimony
    );
}

/// **An observation's content replacement must restate how the new words are
/// known.** Editing `content` with no `provenance` named would leave a system
/// named as the source of words it never held. A refusal makes the caller
/// decide: name provenance again, even to say it is known the same way as
/// before. An inference is not asked: its new words are an inference whoever
/// writes them (see `a_rewrite_of_testimony_belongs_to_the_session_that_wrote_it`).
pub async fn a_content_replacement_without_provenance_is_refused<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-wordswap");
    let captured = capture(
        store,
        NewFact {
            provenance: Provenance::Observation,
            fields: [(READ_FROM.to_string(), "the till".to_string())].into(),
            ..NewFact::about(subject.clone(), "prefers tea", date(2026, 7, 1))
        },
    )
    .await;
    assert_eq!(captured.provenance, Provenance::Observation);

    let err = store
        .update_fact(
            &captured.address(),
            FactPatch {
                content: Some("prefers coffee".to_string()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("a content replacement naming no provenance must be refused");
    assert!(
        matches!(err, MemoryError::UnstatedProvenance),
        "expected UnstatedProvenance, got {err:?}"
    );
    assert_eq!(
        read_back(store, &subject, &captured.id).await.content,
        "prefers tea",
        "a refused edit must leave the fact's content untouched"
    );

    // The paired positive: the same edit, naming provenance, lands.
    let edited = edit(
        store,
        &captured.address(),
        FactPatch {
            content: Some("prefers coffee".to_string()),
            provenance: Some(Provenance::Observation),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(edited.content, "prefers coffee");
    assert_eq!(edited.provenance, Provenance::Observation);
}

/// **A hedge round-trips as itself.** The claim the second field exists
/// for: the operator says something and says they are not sure of it, so
/// `testimony` (they back it) and `open` (they are not sure) are both true
/// and both stored. One field for the two questions makes a session pick
/// which of them to be wrong about.
pub async fn a_hedged_claim_round_trips<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-hedged-word");
    let captured = capture(
        store,
        NewFact {
            provenance: Provenance::Testimony,
            standing: Some(Standing::Open),
            ..NewFact::about(
                subject.clone(),
                "thinks the shop shuts early",
                date(2026, 7, 1),
            )
        },
    )
    .await;
    assert_eq!(captured.provenance, Provenance::Testimony);
    assert_eq!(captured.standing, Standing::Open);
    assert_eq!(read_back(store, &subject, &captured.id).await, captured);
}

/// **A silent standing follows the provenance**, which is what every claim
/// written before this field meant — so only a hedge has to be asked for,
/// and no existing row changed meaning when the column arrived.
pub async fn standing_defaults_to_what_the_provenance_implies<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-silent-standing");
    let said = capture(
        store,
        NewFact {
            provenance: Provenance::Testimony,
            ..NewFact::about(subject.clone(), "opens at seven", date(2026, 7, 1))
        },
    )
    .await;
    assert_eq!(
        said.standing,
        Standing::Settled,
        "the operator's word is settled unless they hedge it"
    );

    let guessed = capture(
        store,
        NewFact::about(
            subject.clone(),
            "probably busy on Fridays",
            date(2026, 7, 2),
        ),
    )
    .await;
    assert_eq!(
        guessed.standing,
        Standing::Open,
        "a claim nobody confirmed is open"
    );

    // Both survive storage, not just the values the domain computed.
    assert_eq!(
        read_back(store, &subject, &said.id).await.standing,
        Standing::Settled
    );
    assert_eq!(
        read_back(store, &subject, &guessed.id).await.standing,
        Standing::Open
    );
}

/// **A capture declares its own standing**, on honour, exactly as it
/// declares its provenance. A derived claim the operator has since
/// confirmed is an ordinary row: the axes are independent, and the gate is
/// on settling an open claim rather than on the pairing.
pub async fn a_capture_declares_its_own_standing<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-unbacked-guess");
    ensure(store, &subject).await;
    let settled = capture(
        store,
        NewFact {
            provenance: Provenance::Inference,
            standing: Some(Standing::Settled),
            ..NewFact::about(subject.clone(), "certainly shuts at nine", date(2026, 7, 1))
        },
    )
    .await;
    assert_eq!(settled.provenance, Provenance::Inference);
    assert_eq!(settled.standing, Standing::Settled);

    // Paired with the default it did not take: silence still resolves from
    // the provenance, so declaring a standing is a choice rather than the
    // only way to get one.
    let open = capture(
        store,
        NewFact::about(subject.clone(), "certainly shuts at nine", date(2026, 7, 1)),
    )
    .await;
    assert_eq!(open.standing, Standing::Open);
}

/// **Settling is the user's move, and it leaves provenance alone.**
///
/// A hedge the operator wrote is testimony from the start, so there is no
/// provenance for a confirmation to promote. What confirmation closes is
/// the standing, and there must still be something for it to close. A
/// promotion that "works" here is one reading a hedge stored as inference,
/// which is a claim mis-stored rather than a claim settled.
pub async fn settling_a_hedge_needs_confirmation_and_keeps_its_provenance<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-settle-gate");
    let hedged = capture(
        store,
        NewFact {
            provenance: Provenance::Testimony,
            standing: Some(Standing::Open),
            ..NewFact::about(subject.clone(), "thinks it shuts early", date(2026, 7, 1))
        },
    )
    .await;

    let err = store
        .update_fact(
            &hedged.address(),
            FactPatch {
                standing: Some(Standing::Settled),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("an unconfirmed settling must be refused");
    assert!(
        matches!(err, MemoryError::UnreceiptedSettling),
        "expected UnreceiptedSettling, got {err:?}"
    );
    assert_eq!(
        read_back(store, &subject, &hedged.id).await.standing,
        Standing::Open,
        "a refused settling must leave the claim untouched"
    );

    let settled = edit(
        store,
        &hedged.address(),
        FactPatch {
            standing: Some(Standing::Settled),
            receipt: Some(Receipt::Confirmed {
                on: date(2026, 7, 2),
                at: "message m4k9xz".into(),
            }),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(settled.standing, Standing::Settled);
    assert_eq!(
        settled.provenance,
        Provenance::Testimony,
        "confirmation closes the hedge; it does not restate who backed the claim"
    );
    let seen = read_back(store, &subject, &hedged.id).await;
    assert_eq!(seen.standing, Standing::Settled);
    assert_eq!(seen.provenance, Provenance::Testimony);
}

/// **Reopening is free**, exactly as demotion to inference is free. Nothing
/// is risked by a claim admitting it might be wrong.
pub async fn reopening_a_settled_claim_needs_no_ceremony<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-reopening");
    let settled = capture(
        store,
        NewFact {
            provenance: Provenance::Testimony,
            ..NewFact::about(subject.clone(), "opens at seven", date(2026, 7, 1))
        },
    )
    .await;
    assert_eq!(settled.standing, Standing::Settled);

    let reopened = edit(
        store,
        &settled.address(),
        FactPatch {
            standing: Some(Standing::Open),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(reopened.standing, Standing::Open);
    assert_eq!(
        read_back(store, &subject, &settled.id).await.standing,
        Standing::Open
    );
}

/// **One axis moves at a time.** A patch names what it changes: promoting a
/// guess says who backs it now and nothing about how sure anyone is, so a
/// caller who means both says both. The alternative is the coupling the
/// second field exists to remove — move one and the other follows.
pub async fn a_patch_moves_only_the_axis_it_names<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-confirmed-guess");
    let guess = capture(
        store,
        NewFact::about(subject.clone(), "probably shuts at nine", date(2026, 7, 1)),
    )
    .await;
    assert_eq!(guess.provenance, Provenance::Inference);
    assert_eq!(guess.standing, Standing::Open);

    let promoted = edit(
        store,
        &guess.address(),
        FactPatch {
            provenance: Some(Provenance::Testimony),
            confirmed_by_user: true,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(promoted.provenance, Provenance::Testimony);
    assert_eq!(
        promoted.standing,
        Standing::Open,
        "a promotion that said nothing about standing moved it anyway"
    );
    assert_eq!(
        read_back(store, &subject, &guess.id).await.standing,
        Standing::Open,
        "…and it reached the store that way"
    );

    // Paired with the positive: naming both is what lands both, so the
    // assertion above is about the silence rather than about a claim that
    // cannot be settled at all.
    let settled = edit(
        store,
        &guess.address(),
        FactPatch {
            standing: Some(Standing::Settled),
            receipt: Some(Receipt::Check("read the closing time off the door".into())),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(settled.provenance, Provenance::Testimony);
    assert_eq!(settled.standing, Standing::Settled);

    // And the reverse silence too: demoting says nothing about standing.
    let demoted = edit(
        store,
        &guess.address(),
        FactPatch {
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(demoted.provenance, Provenance::Inference);
    assert_eq!(demoted.standing, Standing::Settled);
}

/// Demotion needs no ceremony — only promotion is gated.
pub async fn demotion_to_inference_is_free<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-demotable");
    let captured = capture(
        store,
        NewFact {
            provenance: Provenance::Testimony,
            ..NewFact::about(subject.clone(), "said to like winter", date(2026, 7, 1))
        },
    )
    .await;
    let demoted = edit(
        store,
        &captured.address(),
        FactPatch {
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(demoted.provenance, Provenance::Inference);
}

/// An unknown address errors with the addresses that do exist, and writes
/// nothing — the never-guess rule on the update path.
pub async fn update_fact_unknown_address_never_creates<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-missing-row");
    let captured = capture(
        store,
        NewFact::about(subject.clone(), "the only row here", date(2026, 7, 1)),
    )
    .await;
    let ghost = FactAddress::new(subject.clone(), FactId("f999".into()));
    let err = store
        .update_fact(
            &ghost,
            FactPatch {
                content: Some("nope".into()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("an unknown address must error");
    let MemoryError::UnknownFact { nearest, .. } = &err else {
        panic!("expected UnknownFact, got {err:?}");
    };
    assert!(
        nearest.contains(&captured.address().to_string()),
        "the error must list the addresses that do exist: {nearest:?}"
    );

    let facts = store.recall(&subject).await.expect("recall");
    assert_eq!(facts.len(), 1, "nothing was created: {facts:?}");
    assert_eq!(facts[0].content, "the only row here");
}

/// **An address that misses on its HANDLE is an entity miss, not a fact
/// miss.** It came back as "no fact at 'person:zenit#f1'; addresses here:"
/// — a dangling empty list that named nothing and pointed at nothing, while
/// the actual mistake was one field to the left. The two misses have
/// different causes and different fixes, so they say different things: an
/// unknown handle answers with near misses, exactly as `update_entity`
/// does, and a known entity that simply holds no rows says so plainly.
pub async fn update_fact_tells_an_unknown_handle_from_an_empty_entity<M: Memory>(store: &M) {
    let known = EntityId::person("person:contract-addressee");
    add(
        store,
        NewEntity::new(known.clone(), "Addressee", "user-named"),
    )
    .await;

    let nudge = || FactPatch {
        content: Some("nope".into()),
        ..Default::default()
    };

    let typo = EntityId::person("person:contract-addresse");
    let err = store
        .update_fact(
            &FactAddress::new(typo, FactId("f1".into())),
            nudge(),
            &other_caller(),
        )
        .await
        .expect_err("an address on an unknown handle must error");
    let MemoryError::UnknownEntity { nearest, .. } = &err else {
        panic!("a handle that names no entity is an entity miss, got {err:?}");
    };
    assert!(
        nearest.iter().any(|m| m.handle == known),
        "…and it names the near miss the caller probably meant: {nearest:?}"
    );

    // The entity is real; it just has nothing in it yet.
    let err = store
        .update_fact(
            &FactAddress::new(known.clone(), FactId("f1".into())),
            nudge(),
            &other_caller(),
        )
        .await
        .expect_err("an address on an entity with no facts must error");
    let MemoryError::UnknownFact { nearest, .. } = &err else {
        panic!("a real entity with no rows is a fact miss, got {err:?}");
    };
    assert!(
        nearest.is_empty(),
        "there are no addresses to list: {nearest:?}"
    );
    assert!(
        !err.to_string().trim_end().ends_with(':'),
        "the message must not trail off into an empty list: {err}"
    );

    // …and once it holds one, the miss lists what does exist.
    let real = capture(
        store,
        NewFact::about(known.clone(), "the only row here", date(2026, 7, 1)),
    )
    .await;
    let err = store
        .update_fact(
            &FactAddress::new(known, FactId("f999".into())),
            nudge(),
            &other_caller(),
        )
        .await
        .expect_err("an unknown row must still error");
    let MemoryError::UnknownFact { nearest, .. } = &err else {
        panic!("expected UnknownFact, got {err:?}");
    };
    assert!(
        nearest.contains(&real.address().to_string()),
        "got {nearest:?}"
    );
}

// --- structured edges at capture -----------------------------------------

/// An edge is written atomically with its fact and comes back on the read
/// path. This is what makes ask-across an edge walk instead of an AI reading
/// prose, so it is bound by the same read-back invariant as the row itself.
pub async fn capture_writes_an_edge_that_reads_back<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-edged");
    let edge = Edge::new(
        EdgeShape::Location,
        EntityId("place:contract-far-country".into()),
    );
    let captured = capture(
        store,
        NewFact {
            edge: Some(edge.clone()),
            ..NewFact::about(
                subject.clone(),
                "spending the winter away",
                date(2026, 7, 1),
            )
        },
    )
    .await;
    assert_eq!(captured.edge.as_ref(), Some(&edge));

    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(
        seen, captured,
        "the edge must survive read-back byte-identical"
    );
    assert_eq!(seen.edge.map(|e| e.object), Some(edge.object));
}

/// 🚨 **A bot's room enforces its capacity, atomically with the write that
/// **A thought whose pointer is a `thread` lands in the room, structurally.**
/// `thought_room` filters on the edge's SHAPE alone — `Connection` — and
/// never on what kind the edge points at, so a `thread` needs no teaching to
/// the room: it is a kind like any other the moment it exists. The
/// assertion is on the pointer's own address landing in the room, never on
/// a match against the claim's words, which would pass on a room that reads
/// content instead of structure.
pub async fn a_thought_pointing_at_a_thread_is_in_the_room<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-thread-room".into());
    let thread = EntityId("thread:milhouse-moves".into());
    ensure(store, &bot).await;

    let thought = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, thread.clone())),
            ..NewFact::about(bot.clone(), "still on for the spring", date(2026, 7, 1))
        },
    )
    .await;

    let after = store.recall(&bot).await.expect("recall ok");
    let room = thought_room(&after);
    let in_room = room
        .iter()
        .find(|f| f.id == thought.id)
        .expect("a thought pointing at a thread must be in the room");
    assert_eq!(
        in_room.edge.as_ref().map(|e| &e.object),
        Some(&thread),
        "the room's own membership is the pointer's shape, not a read of the thread's own \
         kind or the claim's words: {in_room:?}"
    );
}

/// **A thing carrying no ceiling is refused nothing.** The positive
/// [`a_bots_room_enforces_its_capacity`] and
/// [`a_non_bots_room_enforces_its_capacity_too`] rest on: the room mechanism
/// only ever reads a capacity that is THERE, so a thing that never had one
/// written stays uncapped no matter how many connection-edged claims land
/// on it — never refused, never forced through `drop` or `borrow`.
pub async fn an_uncapped_thing_is_refused_nothing<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-thought-uncapped".into());
    ensure(store, &bot).await;

    for (n, pointer) in [
        EntityId("thing:jukebox".into()),
        EntityId("thing:battery".into()),
        EntityId("thing:the-fern".into()),
        EntityId("thing:the-air-filter".into()),
        EntityId("thing:the-couch".into()),
    ]
    .into_iter()
    .enumerate()
    {
        ensure(store, &pointer).await;
        store
            .capture(NewFact {
                edge: Some(Edge::new(EdgeShape::Connection, pointer.clone())),
                ..NewFact::about(bot.clone(), format!("thought number {n}"), date(2026, 7, 1))
            })
            .await
            .unwrap_or_else(|e| panic!("an uncapped thing must refuse nothing: {e}"));
    }

    let after = store.recall(&bot).await.expect("recall ok");
    assert_eq!(
        thought_room(&after).len(),
        5,
        "every one of the five must have landed, none dropped and none refused"
    );
}

/// **A ceiling is a property of any thing, never a bot's alone.** The same
/// mechanism [`a_bots_room_enforces_its_capacity`] proves on a bot, proven
/// here on a `pet` — structurally, on the same key and the same edge shape,
/// with no kind check anywhere in between. A room at capacity with no drop
/// named is refused exactly as a bot's is.
pub async fn a_non_bots_room_enforces_its_capacity_too<M: Memory>(store: &M) {
    let pet = EntityId("pet:contract-thought-capacity-not-a-bot".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    ensure(store, &pet).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(pet.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;

    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(pet.clone(), "the jukebox needs a needle", date(2026, 7, 2))
        },
    )
    .await;

    // The room holds one, capacity is one — a second with no drop is
    // refused, exactly as it would be for a bot.
    ensure(store, &b).await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            ..NewFact::about(pet.clone(), "the battery needs replacing", date(2026, 7, 3))
        })
        .await
        .expect_err("a full room on a non-bot thing must be refused too, not written");
    match refused {
        MemoryError::RoomFull { live, capacity, .. } => {
            assert_eq!(
                (live, capacity),
                (1, 1),
                "the refusal must say what the room holds, on a thing that is not a bot"
            );
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }
}

/// 🚨 **A refusal names a thing the caller can address it by, never the
/// internal permanent id underneath.** Every entity wears a badge from the
/// moment it is created — see `write_entity`'s own comment on the real
/// store, and the fake's mirror — so `RoomFull`'s subject is at real risk
/// of carrying that opaque token instead of the handle the caller just used
/// to reach it. A refusal a caller cannot resolve is worse than no refusal:
/// it reads as an answer and is not one. The needle is EXACT EQUALITY
/// against the known handle, not a containment or non-empty check — a bare
/// badge is also a non-empty string, and only exact equality against the
/// real handle fails on one.
pub async fn a_room_fulls_subject_is_never_a_bare_badge<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-thought-badge".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    ensure(store, &bot).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 7, 2))
        },
    )
    .await;

    ensure(store, &b).await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            ..NewFact::about(bot.clone(), "the battery needs replacing", date(2026, 7, 3))
        })
        .await
        .expect_err("a full room with no drop named must be refused");
    match refused {
        MemoryError::RoomFull { subject, .. } => {
            assert_eq!(
                subject,
                bot.to_string(),
                "the refusal must name the handle the caller addressed the thing by, not the \
                 permanent id underneath it"
            );
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }
}

/// **A thought that carries a key only its relation may change cannot be dropped
/// to make room.** A full room's new thought names the one it replaces, and the
/// replaced thought is archived in the same act. A write that carries no caller
/// cannot ask who may change a manager, so when the thought named holds the bot's
/// `reports_to` the drop would take the manager off the fold with nobody asked.
/// The room refuses it, shows the room, and the thought stays.
///
/// The positive is the room's own working: a thought that carries no such key is
/// dropped as before, in the case above. The negative here also reads the fold
/// afterwards, so a refusal that still took the manager would not pass.
pub async fn a_thought_carrying_a_guarded_key_cannot_be_dropped_to_make_room<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-room-guarded".into());
    let warden = EntityId("bot:contract-room-warden".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    for id in [&warden, &bot, &a, &b] {
        ensure(store, id).await;
    }
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;
    // The only thought in the room names the bot's manager.
    let holding = capture(
        store,
        state(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            fields: [(crate::memory::REPORTS_TO.to_string(), warden.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "the warden has the jukebox", date(2026, 7, 2))
        }),
    )
    .await;

    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            drop: Some(holding.address()),
            drop_because: Some("making room".into()),
            ..NewFact::about(bot.clone(), "the battery is flat", date(2026, 7, 3))
        })
        .await;
    assert!(
        matches!(refused, Err(MemoryError::RoomFull { .. })),
        "a thought that carries reports_to must not be droppable to make room: {refused:?}",
    );
    let after = store.recall(&bot).await.expect("recall ok");
    let kept = after
        .iter()
        .find(|f| f.id == holding.id)
        .expect("the thought is still there");
    assert_eq!(
        kept.status,
        FactStatus::Active,
        "it was not archived: {kept:?}"
    );
    let fields = thing_fields(store, &bot).await;
    assert_eq!(
        fields.get(crate::memory::REPORTS_TO),
        Some(&warden.to_string()),
        "the manager is still on the fold: {fields:?}",
    );
}

/// **A thought that carries a word the request kind guards is dropped to make
/// room, when it is no request.** `model`, `machine` and `desired` are freeform
/// on every other thing, and a store from before the request kind holds them
/// there. The drop path asks only for the keys that bind a ceiling or the chart
/// (the positive beside `a_thought_carrying_a_guarded_key_cannot_be_dropped_to_make_room`).
pub async fn a_thought_carrying_a_request_word_is_dropped_to_make_room<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-room-model".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    for id in [&bot, &a, &b] {
        ensure(store, id).await;
    }
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;
    // The only thought in the room carries a word only a request guards.
    let holding = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            fields: [("model".to_string(), "kettle".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "the jukebox runs a model", date(2026, 7, 2))
        },
    )
    .await;

    let landed = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            drop: Some(holding.address()),
            drop_because: Some("making room".into()),
            ..NewFact::about(bot.clone(), "the battery is flat", date(2026, 7, 3))
        })
        .await;
    assert!(
        landed.is_ok(),
        "a thought carrying model is no request's, so it is dropped to make room: {landed:?}",
    );
    let after = store.recall(&bot).await.expect("recall ok");
    let dropped = after
        .iter()
        .find(|f| f.id == holding.id)
        .expect("the dropped thought is still on record");
    assert_eq!(
        dropped.status,
        FactStatus::Archived,
        "it was archived: {dropped:?}"
    );
}

/// **A room at capacity, with a live thought and a way to name what leaves
/// would exceed it.** A write into a full room with no drop named is
/// refused, and the refusal carries the room so a caller can choose without
/// a second read. A write naming a live thought to drop lands the new one
/// and archives the named one in the SAME act — never two calls, because a
/// drop with nothing yet written in its place is a state the room must
/// never reach.
pub async fn a_bots_room_enforces_its_capacity<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-thought-capacity".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    let c = EntityId("thing:the-fern".into());
    ensure(store, &bot).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is two", date(2026, 7, 1))
        }),
    )
    .await;

    let first = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 7, 2))
        },
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            ..NewFact::about(bot.clone(), "the kettle is descaling", date(2026, 7, 3))
        },
    )
    .await;

    // The room holds two, its capacity is two — a third with no drop is
    // refused, and the refusal shows the room.
    ensure(store, &c).await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
            ..NewFact::about(bot.clone(), "the fern needs water", date(2026, 7, 4))
        })
        .await
        .expect_err("a full room with no drop named must be refused, not written");
    match refused {
        MemoryError::RoomFull {
            live,
            capacity,
            room,
            ..
        } => {
            assert_eq!(
                (live, capacity),
                (2, 2),
                "the refusal must say what the room holds"
            );
            assert_eq!(
                room.len(),
                2,
                "the refusal must carry the room itself: {room:?}"
            );
            for thought in &room {
                assert_eq!(
                    thought.address().home,
                    bot,
                    "a thought in the refusal must be addressed by the handle, since a caller \
                     names one of them as its drop"
                );
            }
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }

    // Named this time — the same write lands, and the named thought is
    // archived, in the one act.
    let landed = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
            drop: Some(first.address()),
            drop_because: Some("the jukebox got fixed".into()),
            ..NewFact::about(bot.clone(), "the fern needs water", date(2026, 7, 4))
        })
        .await
        .expect("capture should succeed")
        .written()
        .expect("the guard must not block a write that names a valid drop");
    assert_eq!(landed.content, "the fern needs water");

    let after = store.recall(&bot).await.expect("recall ok");
    let dropped = after
        .iter()
        .find(|f| f.id == first.id)
        .expect("the dropped thought is still there, archived");
    assert_eq!(dropped.status, FactStatus::Archived, "{dropped:?}");
    assert_eq!(dropped.details.as_deref(), Some("the jukebox got fixed"));
    let room = thought_room(&after);
    assert_eq!(
        room.len(),
        2,
        "the room stays at two: the drop freed exactly the slot it took"
    );
    assert!(
        room.iter().any(|f| f.id == landed.id),
        "the new thought is in the room: {room:?}"
    );
}

/// **A drop is part of the capture that names it: when a later guard refuses the
/// capture, the thought it named stays live.** The capture below fills a full
/// room with a drop and also sets `working_on` to words that are no handle, which
/// the kind refuses. The refusal leaves the room as it was, with the named thought
/// live and not rewritten, and the same capture without the fault then lands and
/// drops it, which it could not if the first had archived it.
pub async fn a_refused_capture_does_not_drop_the_thought_it_named<M: Memory>(store: &M) {
    // The keys each shipped kind holds, so the later guard has them to judge by:
    // the seed run again changes nothing.
    crate::memory::kinds::seed(store)
        .await
        .expect("the kinds are seeded");
    let bot = EntityId("bot:contract-drop-rolls-back".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    let c = EntityId("thing:the-fern".into());
    ensure(store, &bot).await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is two", date(2026, 7, 1))
        }),
    )
    .await;
    let first = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 7, 2))
        },
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            ..NewFact::about(bot.clone(), "the kettle is descaling", date(2026, 7, 3))
        },
    )
    .await;
    ensure(store, &c).await;
    let before = store.recall(&bot).await.expect("recall ok");

    let faulty = NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
        drop: Some(first.address()),
        drop_because: Some("the jukebox got fixed".into()),
        fields: [(
            "working_on".to_string(),
            "some words, no handle".to_string(),
        )]
        .into_iter()
        .collect(),
        sets: ["working_on".to_string()].into_iter().collect(),
        ..NewFact::about(bot.clone(), "the fern needs water", date(2026, 7, 4))
    };
    store
        .capture(faulty.clone())
        .await
        .expect_err("words under a key that holds a handle are refused");

    let after = store.recall(&bot).await.expect("recall ok");
    let victim = after
        .iter()
        .find(|f| f.id == first.id)
        .expect("the named thought is still there");
    assert_eq!(
        victim.status,
        FactStatus::Active,
        "a refused capture archived the thought it named: {victim:?}"
    );
    assert_eq!(victim.details, None, "{victim:?}");
    assert_eq!(after.len(), before.len(), "nothing was written");

    // Paired: the same capture without the fault lands and drops it.
    let landed = store
        .capture(NewFact {
            fields: Default::default(),
            sets: Default::default(),
            ..faulty
        })
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    let after = store.recall(&bot).await.expect("recall ok");
    assert_eq!(
        after.iter().find(|f| f.id == first.id).map(|f| f.status),
        Some(FactStatus::Archived)
    );
    assert!(after.iter().any(|f| f.id == landed.id));
}

/// **A refused capture into a full room shows each thought whole**, as a recall
/// of it would: the fields it holds and the handle its connection points at
/// today, after the thing it points at was renamed. A caller reads the room in
/// the refusal to choose its drop, so a thought served bare would hide what it
/// holds.
pub async fn a_full_rooms_refusal_serves_each_thought_whole<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-room-whole".into());
    let a = EntityId("thing:contract-room-whole-old".into());
    let renamed = EntityId("thing:contract-room-whole-new".into());
    let c = EntityId("thing:the-fern".into());
    ensure(store, &bot).await;
    ensure(store, &a).await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;
    let held = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            fields: [("mood".to_string(), "calm".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 7, 2))
        },
    )
    .await;
    store
        .rename_entity(
            &a,
            &renamed,
            None,
            date(2026, 7, 3),
            crate::memory::Override::default(),
            None,
        )
        .await
        .expect("rename ok")
        .written()
        .expect("not blocked");
    ensure(store, &c).await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
            ..NewFact::about(bot.clone(), "the fern needs water", date(2026, 7, 4))
        })
        .await
        .expect_err("a full room with no drop named is refused");
    let MemoryError::RoomFull { room, .. } = refused else {
        panic!("expected RoomFull, got {refused:?}");
    };
    let shown = room
        .iter()
        .find(|f| f.id == held.id)
        .expect("the held thought is in the room");
    assert_eq!(
        shown.fields.get("mood").map(String::as_str),
        Some("calm"),
        "{shown:?}"
    );
    assert_eq!(
        shown.edge.as_ref().map(|edge| edge.object.clone()),
        Some(renamed),
        "the connection points at the handle the thing wears now: {shown:?}"
    );
}

/// **A claim made on a thing after a merge gets an id nobody holds.** The merge
/// moves the folded thing's claims under ids of the survivor's own and keeps an
/// account of the merge, so the ids the survivor holds are no longer a run from
/// one. A capture then mints the next id past the highest, never the count of the
/// records, which could name a claim the merge moved.
pub async fn a_claim_made_after_a_merge_gets_an_id_nobody_holds<M: Memory>(store: &M) {
    let keeps = EntityId("thing:contract-ids-keep".into());
    let folds = EntityId("thing:contract-ids-fold".into());
    ensure(store, &keeps).await;
    ensure(store, &folds).await;
    capture(
        store,
        NewFact::about(keeps.clone(), "the survivor", date(2026, 7, 1)),
    )
    .await;
    for n in 0..3 {
        capture(
            store,
            NewFact::about(
                folds.clone(),
                format!("a folded claim {n}"),
                date(2026, 7, 2),
            ),
        )
        .await;
    }
    store
        .merge(
            &folds,
            &keeps,
            Some("one thing filed twice"),
            date(2026, 7, 3),
            &other_caller(),
            Some("session-ids"),
        )
        .await
        .expect("merge ok");

    let held = store.recall(&keeps).await.expect("recall ok");
    let made = capture(
        store,
        NewFact::about(keeps.clone(), "made after the merge", date(2026, 7, 4)),
    )
    .await;
    let after = store.recall(&keeps).await.expect("recall ok");
    assert_eq!(
        after.iter().filter(|f| f.id == made.id).count(),
        1,
        "the new claim's id names one claim: {made:?}"
    );
    assert!(
        held.iter().all(|f| f.id != made.id),
        "the new claim's id is one nobody held: {made:?}"
    );
    assert_eq!(after.len(), held.len() + 1, "exactly one claim was added");
    let number = |id: &FactId| -> u64 {
        id.0.strip_prefix('f')
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("a claim id is f and a number: {id:?}"))
    };
    let highest = held
        .iter()
        .map(|f| number(&f.id))
        .max()
        .expect("held claims");
    assert_eq!(
        number(&made.id),
        highest + 1,
        "the new claim's id is the highest held plus one: {made:?}"
    );
}

/// **A capture with two faults is told the same fault by every store.** The
/// fields are judged before the receipt: a reserved key beside a receipt that
/// names nothing is refused for the key.
pub async fn a_capture_with_a_reserved_key_and_an_empty_receipt_is_told_the_key<M: Memory>(
    store: &M,
) {
    let subject = EntityId("thing:contract-two-faults".into());
    ensure(store, &subject).await;
    let refused = store
        .capture(NewFact {
            receipt: Some(crate::memory::Receipt::Check("  ".into())),
            fields: [(
                RETRACTS.to_string(),
                "thing:contract-two-faults#f1".to_string(),
            )]
            .into_iter()
            .collect(),
            ..NewFact::about(subject.clone(), "two faults", date(2026, 7, 1))
        })
        .await
        .expect_err("a reserved key is refused");
    match refused {
        MemoryError::InvalidFact(why) => assert!(
            why.contains(RETRACTS),
            "the fields are judged first, so the key is named: {why}"
        ),
        other => panic!("expected InvalidFact, got {other:?}"),
    }
}

/// **A bot's own boot seats, and the role its boot claims, are not its own to
/// set.** The seat count is a ceiling the bot it binds cannot write, exactly as its room's capacity is:
/// an edit naming it is refused for the bot that owns the handle and lands for
/// another identity. Both halves, or a guard that refused every identity would
/// pass.
pub async fn a_bots_own_boot_seats_are_not_its_own_to_set<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-ceiling-fold".into());
    ensure(store, &bot).await;
    // The seat count and the role the bot's boot claims are the same kind of
    // key: a thing the bot would be granting itself.
    for (key, value) in [(RULE_SEATS, "8"), (CLAIMS_ROLE, "dispatch")] {
        let record = capture(
            store,
            NewFact::about(
                bot.clone(),
                "a rule about nothing in particular",
                date(2026, 8, 1),
            ),
        )
        .await;
        let patch = FactPatch {
            fields: [(key.to_string(), value.to_string())].into_iter().collect(),
            ..Default::default()
        };
        let refused = store
            .update_fact(&record.address(), patch.clone(), &bot)
            .await
            .expect_err("a bot cannot set its own ceiling");
        assert!(
            matches!(&refused, MemoryError::KeyNotYours { key: held, .. } if held == key),
            "expected KeyNotYours naming {key}, got {refused:?}"
        );
        store
            .update_fact(&record.address(), patch, &other_caller())
            .await
            .expect("the same change lands for another identity");
    }
}

/// **The ceiling guard reads the FOLD, not the key this write spells.**
/// Four paths change a subject's own folded [`THOUGHT_CAPACITY`] without
/// naming the key the way a fresh capture does: whitespace around the key,
/// [`FactPatch::clear_fields`], a status flip to archived, and a retraction.
/// Each is refused for the caller who owns the handle, and lands for
/// another identity making the same change — proving the guard reads who is
/// calling, not merely what changed.
pub async fn the_ceiling_guard_reads_the_fold_across_every_edit_and_retract_path<M: Memory>(
    store: &M,
) {
    let bot = EntityId("bot:contract-ceiling-fold".into());
    ensure(store, &bot).await;

    // Path 1: a key that differs from the ceiling's only by whitespace.
    // `apply_patch` trims the key before it lands, so the fold sees
    // `THOUGHT_CAPACITY` even though this write never spells it exactly.
    let whitespace_target = capture(
        store,
        NewFact::about(
            bot.clone(),
            "nothing to do with capacity yet",
            date(2026, 8, 1),
        ),
    )
    .await;
    let whitespace_patch = state_patch(FactPatch {
        fields: [(format!(" {THOUGHT_CAPACITY}"), "5".to_string())]
            .into_iter()
            .collect(),
        ..Default::default()
    });
    let refused = store
        .update_fact(&whitespace_target.address(), whitespace_patch.clone(), &bot)
        .await
        .expect_err("a whitespace-padded ceiling key must still be refused for its own subject");
    assert!(
        matches!(refused, MemoryError::KeyNotYours { .. }),
        "expected KeyNotYours, got {refused:?}"
    );
    store
        .update_fact(
            &whitespace_target.address(),
            whitespace_patch,
            &other_caller(),
        )
        .await
        .expect("the same change lands for another identity")
        .written()
        .expect("the guard must not block another identity's write");

    // Path 2: `clear_fields`, which names the key to take off rather than a
    // new value — the raw-write guard this replaces only ever read `fields`.
    let cleared = capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is two", date(2026, 8, 2))
        }),
    )
    .await;
    let clear_patch = FactPatch {
        clear_fields: vec![THOUGHT_CAPACITY.to_string()],
        ..Default::default()
    };
    let refused = store
        .update_fact(&cleared.address(), clear_patch.clone(), &bot)
        .await
        .expect_err("clearing its own ceiling key must be refused for its own subject");
    assert!(
        matches!(refused, MemoryError::KeyNotYours { .. }),
        "expected KeyNotYours, got {refused:?}"
    );
    store
        .update_fact(&cleared.address(), clear_patch, &other_caller())
        .await
        .expect("clearing the key lands for another identity")
        .written()
        .expect("the guard must not block another identity's write");

    // Path 3: archiving the record that carries the newest write — the
    // fold drops the key exactly as a clear would.
    let archived_subject = capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "3".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is three", date(2026, 8, 3))
        }),
    )
    .await;
    let archive_patch = FactPatch {
        status: Some(FactStatus::Archived),
        ..Default::default()
    };
    let refused = store
        .update_fact(&archived_subject.address(), archive_patch.clone(), &bot)
        .await
        .expect_err("archiving the record that carries its own ceiling must be refused");
    assert!(
        matches!(refused, MemoryError::KeyNotYours { .. }),
        "expected KeyNotYours, got {refused:?}"
    );
    store
        .update_fact(&archived_subject.address(), archive_patch, &other_caller())
        .await
        .expect("archiving it lands for another identity")
        .written()
        .expect("the guard must not block another identity's write");

    // Path 4: retracting the record that carries the newest write — the
    // one-way twin of archiving, through its own verb.
    let retracted_subject = capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "4".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is four", date(2026, 8, 4))
        }),
    )
    .await;
    let refused = store
        .retract(
            &retracted_subject.address(),
            Some("testing the ceiling guard"),
            date(2026, 8, 5),
            &bot,
            None,
        )
        .await
        .expect_err("retracting the record that carries its own ceiling must be refused");
    assert!(
        matches!(refused, MemoryError::KeyNotYours { .. }),
        "expected KeyNotYours, got {refused:?}"
    );
    store
        .retract(
            &retracted_subject.address(),
            Some("testing the ceiling guard"),
            date(2026, 8, 5),
            &other_caller(),
            None,
        )
        .await
        .expect("retracting it lands for another identity");
}

/// **`update_fact` can turn an ordinary claim into a thought**, by drawing
/// the connection edge that makes it one — a path `capture`'s own room
/// check never sees, because nothing was ever added. A full room refuses
/// that edit exactly as it refuses a new thought with no drop named; a room
/// with space still takes it.
pub async fn update_fact_drawing_a_connection_edge_into_a_full_room_is_refused<M: Memory>(
    store: &M,
) {
    let bot = EntityId("bot:contract-ceiling-room-via-edit".into());
    let a = EntityId("thing:jukebox".into());
    let c = EntityId("thing:the-fern".into());
    ensure(store, &bot).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 8, 6))
        }),
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 8, 7))
        },
    )
    .await;

    // An ordinary claim, not yet a thought: it draws no edge.
    let plain = capture(
        store,
        NewFact::about(
            bot.clone(),
            "the fern is on the windowsill",
            date(2026, 8, 8),
        ),
    )
    .await;

    ensure(store, &c).await;
    let refused = store
        .update_fact(
            &plain.address(),
            FactPatch {
                edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("drawing a connection edge into a full room must be refused, not written");
    assert!(
        matches!(refused, MemoryError::RoomFull { .. }),
        "expected RoomFull, got {refused:?}"
    );

    // With room to spare, the same edit lands.
    let roomy = EntityId("bot:contract-ceiling-room-with-space".into());
    ensure(store, &roomy).await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(roomy.clone(), "capacity is two", date(2026, 8, 6))
        }),
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(
                roomy.clone(),
                "the jukebox needs a needle",
                date(2026, 8, 7),
            )
        },
    )
    .await;
    let plain_in_roomy = capture(
        store,
        NewFact::about(
            roomy.clone(),
            "the fern is on the windowsill",
            date(2026, 8, 8),
        ),
    )
    .await;
    let landed = store
        .update_fact(
            &plain_in_roomy.address(),
            FactPatch {
                edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("a room with space still takes the edit")
        .written()
        .expect("the guard must not block a write that fits");
    assert_eq!(landed.id, plain_in_roomy.id);
}

/// **A thought's body is capped, at its container's own value or the
/// default.** [`DEFAULT_THOUGHT_BODY_CAP`] governs a container that carries
/// a [`THOUGHT_CAPACITY`] and has never written [`THOUGHT_BODY_CAP`] of its
/// own; a container that has written one governs at that value instead,
/// capacity or not. Either way the boundary is exact: at the cap lands, one
/// character over is refused. An ordinary claim — no connection edge — is
/// never capped, at any length.
pub async fn a_thoughts_body_is_capped_at_its_containers_own_value_or_the_default<M: Memory>(
    store: &M,
) {
    let bot = EntityId("bot:contract-thought-body-cap-default".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    ensure(store, &bot).await;
    ensure(store, &a).await;
    ensure(store, &b).await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "10".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is ten", date(2026, 8, 9))
        }),
    )
    .await;

    let at_cap = "x".repeat(DEFAULT_THOUGHT_BODY_CAP);
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), &at_cap, date(2026, 8, 10))
        },
    )
    .await;

    let over_cap = "x".repeat(DEFAULT_THOUGHT_BODY_CAP + 1);
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            ..NewFact::about(bot.clone(), &over_cap, date(2026, 8, 11))
        })
        .await
        .expect_err("a thought one character over the default cap must be refused");
    match refused {
        MemoryError::ThoughtTooLong { len, cap, .. } => {
            assert_eq!(
                (len, cap),
                (DEFAULT_THOUGHT_BODY_CAP + 1, DEFAULT_THOUGHT_BODY_CAP),
                "the refusal must say how long the thought is and what it is capped at"
            );
        }
        other => panic!("expected ThoughtTooLong, got {other:?}"),
    }

    // A container with its own field caps at its own value, not the default,
    // and it is bound by it with no capacity at all.
    let narrow = EntityId("bot:contract-thought-body-cap-custom".into());
    let c = EntityId("thing:the-fern".into());
    let d = EntityId("thing:teapot".into());
    ensure(store, &narrow).await;
    ensure(store, &c).await;
    ensure(store, &d).await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "5".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(narrow.clone(), "cap is five", date(2026, 8, 12))
        }),
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
            ..NewFact::about(narrow.clone(), "abcde", date(2026, 8, 13))
        },
    )
    .await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, d.clone())),
            ..NewFact::about(narrow.clone(), "abcdef", date(2026, 8, 14))
        })
        .await
        .expect_err("a thought over the container's own cap must be refused");
    match refused {
        MemoryError::ThoughtTooLong { len, cap, .. } => {
            assert_eq!(
                (len, cap),
                (6, 5),
                "the container's own cap must govern, not the default"
            );
        }
        other => panic!("expected ThoughtTooLong, got {other:?}"),
    }

    // An ordinary claim — no edge — is never capped, at any length.
    let plain_len = DEFAULT_THOUGHT_BODY_CAP * 3;
    let long_plain = capture(
        store,
        NewFact::about(bot.clone(), "y".repeat(plain_len), date(2026, 8, 15)),
    )
    .await;
    assert_eq!(long_plain.content.chars().count(), plain_len);

    // A bot that wrote neither key is not capped: the default binds only a
    // container carrying a thought capacity, so the same long thought lands.
    let free = EntityId("bot:contract-thought-body-cap-none".into());
    ensure(store, &free).await;
    let long_thought = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, d.clone())),
            ..NewFact::about(
                free.clone(),
                "z".repeat(DEFAULT_THOUGHT_BODY_CAP + 100),
                date(2026, 8, 16),
            )
        },
    )
    .await;
    assert_eq!(
        long_thought.content.chars().count(),
        DEFAULT_THOUGHT_BODY_CAP + 100,
        "a bot with neither key is not capped"
    );
}

/// **A thought's details count against its body cap, and an ordinary claim's do
/// not.** The cap measures content and details together, with the details as
/// they are stored (trimmed): at the cap lands, one character over is refused,
/// through a fresh capture and through an edit of the details. The same details
/// on a claim with no connection edge land at any length, and an edit that
/// touches neither content nor details still lands on a thought that was
/// seeded over the cap. Each refusal rests on the landing beside it.
pub async fn a_thoughts_details_count_against_its_body_cap<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-thought-details-cap".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    let c = EntityId("thing:the-fern".into());
    for id in [&bot, &a, &b, &c] {
        ensure(store, id).await;
    }
    let cap_of = |cap: &str, day: i8| {
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), cap.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), format!("cap is {cap}"), date(2026, 11, day))
        })
    };
    capture(store, cap_of("10", 1)).await;
    let thought = |to: &EntityId, content: &str, details: &str, day: i8| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, to.clone())),
        details: Some(details.to_string()),
        ..NewFact::about(bot.clone(), content, date(2026, 11, day))
    };

    // At the cap lands: five of content and five of details are ten. The
    // details' edge whitespace is not stored, so it is not counted.
    capture(store, thought(&a, "abcde", "  fghij  ", 2)).await;
    // One over is refused, and says the length of both together.
    let refused = store
        .capture(thought(&b, "abcde", "fghijk", 3))
        .await
        .expect_err("content and details one character over the cap must be refused");
    match refused {
        MemoryError::ThoughtTooLong { len, cap, .. } => {
            assert_eq!((len, cap), (11, 10), "the refusal counts both together");
        }
        other => panic!("expected ThoughtTooLong, got {other:?}"),
    }
    // The same details on an ordinary claim, with no connection edge, land.
    let long = "d".repeat(DEFAULT_THOUGHT_BODY_CAP * 4);
    let plain = capture(
        store,
        NewFact {
            details: Some(long.clone()),
            ..NewFact::about(bot.clone(), "abcde", date(2026, 11, 4))
        },
    )
    .await;
    assert_eq!(plain.details.as_deref(), Some(long.as_str()));

    // An edit of the details that pushes a thought over is refused; one that
    // keeps it under lands.
    let held = capture(store, thought(&c, "abc", "def", 5)).await;
    let refused = store
        .update_fact(
            &held.address(),
            FactPatch {
                details: Some("defghijklmnop".into()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("an edit of the details that passes the cap must be refused");
    assert!(
        matches!(
            refused,
            MemoryError::ThoughtTooLong {
                len: 16,
                cap: 10,
                ..
            }
        ),
        "expected ThoughtTooLong 16 over 10, got {refused:?}"
    );
    store
        .update_fact(
            &held.address(),
            FactPatch {
                details: Some("defg".into()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("details that keep the thought under the cap land");

    // A thought seeded over the cap, before the cap was written, still takes an
    // edit that touches neither its content nor its details, including a resend
    // of the same details with the edge whitespace the store trims.
    let seeded = EntityId("bot:contract-thought-details-seeded".into());
    ensure(store, &seeded).await;
    let over = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            details: Some("s".repeat(30)),
            ..NewFact::about(seeded.clone(), "abcde", date(2026, 11, 6))
        },
    )
    .await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "10".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(seeded.clone(), "cap is 10", date(2026, 11, 7))
        }),
    )
    .await;
    for (day, details) in [
        (1, None),
        (2, Some("s".repeat(30))),
        (3, Some(format!("  {}\n", "s".repeat(30)))),
    ] {
        store
            .update_fact(
                &over.address(),
                FactPatch {
                    stale_after: Some(date(2026, 12, day)),
                    details,
                    ..Default::default()
                },
                &other_caller(),
            )
            .await
            .expect("a metadata edit with unchanged normalized details must land")
            .written()
            .expect("nothing blocks the metadata edit");
        let read = read_back(store, &seeded, &over.id).await;
        assert_eq!(read.stale_after, Some(date(2026, 12, day)));
        assert_eq!(read.details, over.details, "the body stays as stored");
    }
    let refused = store
        .update_fact(
            &over.address(),
            FactPatch {
                details: Some("s".repeat(31)),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("changed details still recheck the legacy thought's cap");
    assert!(
        matches!(
            refused,
            MemoryError::ThoughtTooLong {
                len: 36,
                cap: 10,
                ..
            }
        ),
        "expected ThoughtTooLong 36 over 10, got {refused:?}"
    );
}

/// **The default body cap binds only a thing that carries a thought
/// capacity of its own** (decision 347). The same long connection-edged
/// claim lands on a thing with no capacity and is refused on a thing that
/// has one, through a fresh capture and through the edit that makes an
/// ordinary claim a thought. Paired in one case: each refusal rests on the
/// landing beside it, so a store that never capped anything fails the
/// second half and a store that capped everything fails the first.
pub async fn the_default_body_cap_binds_only_a_thing_that_carries_a_capacity<M: Memory>(store: &M) {
    let free = EntityId("person:contract-no-capacity-long-thought".into());
    let bound = EntityId("thing:contract-capacity-long-thought".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    let c = EntityId("thing:the-fern".into());
    let d = EntityId("thing:teapot".into());
    for id in [&free, &bound, &a, &b, &c, &d] {
        ensure(store, id).await;
    }
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "10".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bound.clone(), "capacity is ten", date(2026, 10, 1))
        }),
    )
    .await;
    let long = "x".repeat(DEFAULT_THOUGHT_BODY_CAP + 1);

    // A fresh capture.
    let landed = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(free.clone(), &long, date(2026, 10, 2))
        },
    )
    .await;
    assert_eq!(landed.content.chars().count(), long.chars().count());
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bound.clone(), &long, date(2026, 10, 3))
        })
        .await
        .expect_err("the same claim on a thing with a capacity is over the default cap");
    assert!(
        matches!(refused, MemoryError::ThoughtTooLong { .. }),
        "expected ThoughtTooLong, got {refused:?}"
    );

    // The edit that makes an ordinary claim a thought.
    let long_free = capture(
        store,
        NewFact::about(free.clone(), &long, date(2026, 10, 4)),
    )
    .await;
    store
        .update_fact(
            &long_free.address(),
            FactPatch {
                edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("a thing with no capacity is not bound by the default cap on an edit either");
    let long_bound = capture(
        store,
        NewFact::about(bound.clone(), &long, date(2026, 10, 5)),
    )
    .await;
    let refused = store
        .update_fact(
            &long_bound.address(),
            FactPatch {
                edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("the edit makes a thought over the default cap on a thing with a capacity");
    assert!(
        matches!(refused, MemoryError::ThoughtTooLong { .. }),
        "expected ThoughtTooLong, got {refused:?}"
    );

    // An explicit cap binds wherever it is set: the thing with no capacity
    // and a cap of its own is refused over that cap.
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "5".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(free.clone(), "cap is five", date(2026, 10, 6))
        }),
    )
    .await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, d.clone())),
            ..NewFact::about(free.clone(), "abcdef", date(2026, 10, 7))
        })
        .await
        .expect_err("an explicit cap binds a thing with no capacity");
    match refused {
        MemoryError::ThoughtTooLong { cap, .. } => assert_eq!(cap, 5),
        other => panic!("expected ThoughtTooLong, got {other:?}"),
    }
}

/// **`update_fact` faces the same cap capture does** — rewriting a thought's
/// content past its container's cap is refused exactly as a fresh capture
/// over the cap is, and so is an edit that draws the connection edge onto an
/// already-long claim, turning it into a thought that is over the cap the
/// moment it becomes one.
pub async fn update_fact_over_the_body_cap_is_refused_on_content_and_on_the_edge_that_makes_it_a_thought<
    M: Memory,
>(
    store: &M,
) {
    let bot = EntityId("bot:contract-thought-body-cap-via-edit".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    ensure(store, &bot).await;
    ensure(store, &a).await;
    ensure(store, &b).await;
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "10".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "cap is ten", date(2026, 8, 16))
        }),
    )
    .await;

    // Rewriting content past the cap on an existing thought.
    let thought = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "0123456789", date(2026, 8, 17))
        },
    )
    .await;
    let refused = store
        .update_fact(
            &thought.address(),
            FactPatch {
                content: Some("01234567890".to_string()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("rewriting a thought's content one character past its cap must be refused");
    assert!(
        matches!(refused, MemoryError::ThoughtTooLong { .. }),
        "expected ThoughtTooLong, got {refused:?}"
    );
    // The same length edit still lands.
    store
        .update_fact(
            &thought.address(),
            FactPatch {
                content: Some("9876543210".to_string()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("a same-length rewrite at the cap must still land");

    // An edit that draws the connection edge onto an already-long ordinary
    // claim turns it into a thought, over the cap the moment it becomes one.
    let long_plain = capture(
        store,
        NewFact::about(
            bot.clone(),
            "this claim is far longer than ten",
            date(2026, 8, 18),
        ),
    )
    .await;
    let refused = store
        .update_fact(
            &long_plain.address(),
            FactPatch {
                edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("drawing a connection edge onto content already over the cap must be refused");
    assert!(
        matches!(refused, MemoryError::ThoughtTooLong { .. }),
        "expected ThoughtTooLong, got {refused:?}"
    );
}

/// **The body cap is a self-ceiling too, on the fold** — the same rule
/// [`the_ceiling_guard_reads_the_fold_across_every_edit_and_retract_path`]
/// proves for [`THOUGHT_CAPACITY`], proven here for [`THOUGHT_BODY_CAP`]:
/// once set, the container it binds cannot change it through an edit that
/// moves the fold, and another identity still can. (The raw check on a
/// fresh capture's own fields is `refuses_unlicensed_write`, which this suite
/// does not reach — it runs at the MCP boundary, not inside the domain
/// trait's `capture`, exactly as it already did for `THOUGHT_CAPACITY`
/// before this change.)
pub async fn a_thing_cannot_set_its_own_thought_body_cap_either<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-thought-body-cap-self".into());
    ensure(store, &bot).await;

    // Clearing it out from under the fold is refused for the bot, and lands
    // for another identity — the same fold-based path proven for capacity.
    let setter = capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "60".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "cap is sixty", date(2026, 8, 20))
        }),
    )
    .await;
    let clear_patch = FactPatch {
        clear_fields: vec![THOUGHT_BODY_CAP.to_string()],
        ..Default::default()
    };
    let refused = store
        .update_fact(&setter.address(), clear_patch.clone(), &bot)
        .await
        .expect_err("clearing its own body cap must be refused for its own subject");
    assert!(
        matches!(refused, MemoryError::KeyNotYours { .. }),
        "expected KeyNotYours, got {refused:?}"
    );
    store
        .update_fact(&setter.address(), clear_patch, &other_caller())
        .await
        .expect("clearing the key lands for another identity")
        .written()
        .expect("the guard must not block another identity's write");
}

/// **The cap runs on a content change, never on an edit that leaves an
/// existing thought's content exactly as it was.** A thought captured while
/// its container's cap was wide (or unset) can end up over a cap the
/// container is later given — the same shape old code would have left
/// behind before this guard existed. An edit that does not touch the
/// content must still land; a rewrite that names new content over the cap
/// is refused exactly as a fresh capture would be.
pub async fn an_edit_that_leaves_an_over_cap_thoughts_content_untouched_still_lands<M: Memory>(
    store: &M,
) {
    let bot = EntityId("bot:contract-thought-cap-grandfathered".into());
    let a = EntityId("thing:jukebox".into());
    ensure(store, &bot).await;
    ensure(store, &a).await;

    // Captured while the container names no cap of its own — the default is
    // 200, and this content is well under it.
    //
    // **Written by a session, and rewritten by it**: the thought is promoted to
    // testimony below, and only the session that wrote testimony may rewrite it.
    let thought = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            session: Some("contract-cap-session".to_string()),
            ..NewFact::about(
                bot.clone(),
                "the jukebox needs a needle today",
                date(2026, 8, 21),
            )
        },
    )
    .await;
    // Another identity narrows the cap under what this thought already
    // holds — the container's own field, set after the fact.
    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_BODY_CAP.to_string(), "10".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "cap is ten now", date(2026, 8, 22))
        }),
    )
    .await;

    // An edit that does not touch the content lands, even though the
    // content it leaves in place is already over the container's cap.
    store
        .update_fact(
            &thought.address(),
            FactPatch {
                provenance: Some(Provenance::Testimony),
                confirmed_by_user: true,
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("an edit that does not touch the content must land over a cap set after capture");

    // A rewrite of the content to another over-cap text is refused.
    let refused = store
        .update_fact(
            &thought.address(),
            FactPatch {
                content: Some("a different needle, also too long for ten".to_string()),
                provenance: Some(Provenance::Inference),
                session: Some("contract-cap-session".to_string()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("rewriting the content to another over-cap text must be refused");
    assert!(
        matches!(refused, MemoryError::ThoughtTooLong { .. }),
        "expected ThoughtTooLong, got {refused:?}"
    );
}

/// **The room only grows when a record newly joins it, never on an edit to
/// a thought already counted.** A room can sit over its own capacity —
/// a borrow, spent and not yet repaid — and that is an allowed state an
/// unrelated edit must not re-judge. Drawing a NEW thought into that same
/// room is a different question, and it is still refused.
pub async fn an_edit_to_a_thought_already_in_an_over_capacity_room_still_lands<M: Memory>(
    store: &M,
) {
    let bot = EntityId("bot:contract-room-over-capacity-edit".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    let c = EntityId("thing:the-fern".into());
    ensure(store, &bot).await;
    ensure(store, &a).await;
    ensure(store, &b).await;
    ensure(store, &c).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 8, 23))
        }),
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 8, 24))
        },
    )
    .await;
    // Borrowed over the ceiling — the room now holds two against a capacity
    // of one, the allowed overdraw.
    let borrowed = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            borrow: true,
            ..NewFact::about(
                bot.clone(),
                "the battery needs replacing",
                date(2026, 8, 25),
            )
        })
        .await
        .expect("capture ok")
        .written()
        .expect("a borrow lands over the ceiling");

    // An edit to the borrowed thought that does not grow the room lands,
    // even though the room it sits in is already over capacity.
    store
        .update_fact(
            &borrowed.address(),
            FactPatch {
                provenance: Some(Provenance::Testimony),
                confirmed_by_user: true,
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact ok")
        .written()
        .expect("an edit that does not grow the room must land even over capacity");

    // Drawing a NEW thought into that same room is still refused.
    let plain = capture(
        store,
        NewFact::about(
            bot.clone(),
            "the fern is on the windowsill",
            date(2026, 8, 26),
        ),
    )
    .await;
    let refused = store
        .update_fact(
            &plain.address(),
            FactPatch {
                edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect_err("drawing a new thought into an over-capacity room must be refused");
    // **The refusal lists the room by addresses a caller can edit by.** Its
    // way forward is to archive thoughts from this list, so an address under
    // the permanent id rather than the handle is one `update_fact` refuses.
    match refused {
        MemoryError::RoomFull { room, live, .. } => {
            assert_eq!(live, 2, "the room holds the thought and the borrowed one");
            assert_eq!(room.len(), live, "the refusal carries the room itself");
            for thought in &room {
                assert_eq!(
                    thought.address().home,
                    bot,
                    "a thought in the refusal must be addressed by the handle the caller \
                     reached the room by, not the permanent id underneath it"
                );
            }
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }
}

/// **The emergency reserve — usable once, and only once.** A full room with
/// no drop named is ordinarily refused (proven by
/// [`a_bots_room_enforces_its_capacity`], this case's own positive twin);
/// naming `borrow` instead lets that write land anyway, over the ceiling —
/// visibly, since the room the very next read returns now holds one more
/// than its own capacity. A second write that also tries to borrow, with
/// the debt still outstanding, is refused exactly as an ordinary full room
/// is: the reserve does not stack.
pub async fn a_borrow_crosses_the_ceiling_exactly_once<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-thought-borrow".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    let c = EntityId("thing:the-fern".into());
    ensure(store, &bot).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;
    capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 7, 2))
        },
    )
    .await;

    // The room holds one, capacity is one — borrowed rather than refused.
    ensure(store, &b).await;
    let borrowed = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            borrow: true,
            ..NewFact::about(bot.clone(), "the battery needs replacing", date(2026, 7, 3))
        })
        .await
        .expect("a borrow at exactly capacity must land, not refuse")
        .written()
        .expect("the guard must not block a genuine borrow");
    assert_eq!(borrowed.content, "the battery needs replacing");

    let after = store.recall(&bot).await.expect("recall ok");
    let room = thought_room(&after);
    assert_eq!(
        room.len(),
        2,
        "the room is visibly over its own capacity of one: {room:?}"
    );

    // The debt is outstanding — a second borrow is refused, not honoured.
    ensure(store, &c).await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
            borrow: true,
            ..NewFact::about(bot.clone(), "the fern needs water", date(2026, 7, 4))
        })
        .await
        .expect_err("a room already over capacity must refuse a second borrow");
    match refused {
        MemoryError::RoomFull { live, capacity, .. } => {
            assert_eq!(
                (live, capacity),
                (2, 1),
                "the refusal must show the debt still outstanding"
            );
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }
}

/// 🚨 **An aged thought frees a room's slot without archiving anything.**
/// `aged_before` is an ordinary [`NewFact`] field — the caller's own
/// arithmetic, supplied directly here, since this test asks whether the
/// STORE'S OWN wiring (the touched-moment lookup and `split_by_age`) reads
/// it correctly, not whether `Sessions` computes it. A thought written
/// before the cutoff is excluded from the live count; one written after it
/// is not, and neither is ever archived by ageing alone.
pub async fn an_aged_thought_frees_the_room<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-thought-aging".into());
    let a = EntityId("thing:the-couch".into());
    let b = EntityId("thing:the-air-filter".into());
    ensure(store, &bot).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;

    let old = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the couch needs a leg fixed", date(2026, 7, 2))
        },
    )
    .await;

    let cutoff = jiff::Timestamp::now();

    // The room holds one, capacity is one — a plain count would refuse
    // this. The old thought was written before the cutoff, so it ages out
    // and the write lands with nothing dropped.
    ensure(store, &b).await;
    let fresh = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            aged_before: Some(cutoff),
            ..NewFact::about(bot.clone(), "the fern needs water", date(2026, 7, 3))
        })
        .await
        .expect("capture should succeed")
        .written()
        .unwrap_or_else(|| panic!("the aged thought must free the room without a drop"));
    assert_eq!(fresh.content, "the fern needs water");

    // **Not archived.** An aged-out thought is excluded from the count,
    // never touched.
    let after = store.recall(&bot).await.expect("recall ok");
    let old_read = after
        .iter()
        .find(|f| f.id == old.id)
        .expect("the aged thought is still there");
    assert_eq!(
        old_read.status,
        FactStatus::Active,
        "ageing must not archive a row: {old_read:?}"
    );

    // The room now nominally holds two, capacity is still one — a third
    // is refused, and the refusal must say one thought aged out of the
    // count.
    let c = EntityId("thing:the-furnace".into());
    ensure(store, &c).await;
    let refused = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, c.clone())),
            aged_before: Some(cutoff),
            ..NewFact::about(bot.clone(), "the furnace needs a filter", date(2026, 7, 4))
        })
        .await
        .expect_err("capacity one, with the fresh thought still live, must refuse a third");
    match refused {
        MemoryError::RoomFull { aged_out, .. } => {
            assert_eq!(
                aged_out, 1,
                "the refusal must say the aged thought is not counted against the room"
            );
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }
}

/// 🚨 **An edit that makes a claim a thought counts the room the way a
/// capture counts it: a thought aged out of the room does not fill a slot.**
/// Paired in one case: the same edit, refused when nothing is aged out and
/// landed when the caller's cutoff ages the one live thought, and the
/// refusal that follows says how many aged thoughts it left out of the
/// count. Without the first half the second passes on a store that ignores
/// capacity on an edit.
pub async fn an_edit_into_a_room_counts_it_the_way_a_capture_does<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-edit-ages-room".into());
    let a = EntityId("thing:the-couch".into());
    let b = EntityId("thing:the-air-filter".into());
    let c = EntityId("thing:the-furnace".into());
    ensure(store, &bot).await;
    ensure(store, &b).await;
    ensure(store, &c).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 7, 1))
        }),
    )
    .await;
    let old = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the couch needs a leg fixed", date(2026, 7, 2))
        },
    )
    .await;
    let plain = capture(
        store,
        NewFact::about(bot.clone(), "the filter is in the hall", date(2026, 7, 3)),
    )
    .await;

    let cutoff = jiff::Timestamp::now();
    let draw = |object: &EntityId, aged_before| FactPatch {
        edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
        aged_before,
        ..Default::default()
    };

    // No cutoff: the one live thought fills the one slot.
    let refused = store
        .update_fact(&plain.address(), draw(&b, None), &other_caller())
        .await
        .expect_err("a full room refuses an edit that makes a second thought");
    match refused {
        MemoryError::RoomFull { aged_out, .. } => assert_eq!(aged_out, 0, "nothing is aged yet"),
        other => panic!("expected RoomFull, got {other:?}"),
    }

    // With a cutoff after the old thought's last write, the old thought is
    // aged out of the count and the same edit lands, with nothing dropped.
    let landed = store
        .update_fact(&plain.address(), draw(&b, Some(cutoff)), &other_caller())
        .await
        .expect("the aged thought frees the slot")
        .written()
        .unwrap_or_else(|| panic!("the guard must not block an edit into a room with a free slot"));
    assert_eq!(landed.content, "the filter is in the hall");
    let after = store.recall(&bot).await.expect("recall ok");
    let old_read = after
        .iter()
        .find(|f| f.id == old.id)
        .expect("the aged thought is still there");
    assert_eq!(
        old_read.status,
        FactStatus::Active,
        "ageing must not archive a row: {old_read:?}"
    );

    // The room now nominally holds two. A third is refused, and the refusal
    // names the one thought it did not count.
    let second_plain = capture(
        store,
        NewFact::about(
            bot.clone(),
            "the furnace is in the cellar",
            date(2026, 7, 4),
        ),
    )
    .await;
    let refused = store
        .update_fact(
            &second_plain.address(),
            draw(&c, Some(cutoff)),
            &other_caller(),
        )
        .await
        .expect_err("the fresh thought still fills the one slot");
    match refused {
        MemoryError::RoomFull { aged_out, live, .. } => {
            assert_eq!(aged_out, 1, "the refusal says one thought was not counted");
            assert_eq!(live, 1, "the room as it stands is the one fresh thought");
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }
}

/// 🚨 **A thought that has aged out of a full room cannot be touched back into
/// it.** Touching a quiet thought (a keep, or any edit) puts it inside the window
/// again, so it is weighed against the room as a new thought is: refused when the
/// room is full, naming the live thoughts and how many it left out of the count,
/// and landed when a slot is free. A thought that is still live is never judged:
/// keeping it in a full room is an ordinary edit. Without the last half, the
/// first passes on a store that refuses every edit to a full room.
pub async fn touching_an_aged_thought_into_a_full_room_is_refused<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-keep-aged-room".into());
    let a = EntityId("thing:the-couch".into());
    let b = EntityId("thing:the-air-filter".into());
    let c = EntityId("thing:the-furnace".into());
    ensure(store, &bot).await;
    ensure(store, &a).await;
    ensure(store, &b).await;
    ensure(store, &c).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "2".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is two", date(2026, 7, 1))
        }),
    )
    .await;
    let thought = |object: &EntityId, words: &str, aged_before| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
        aged_before,
        ..NewFact::about(bot.clone(), words, date(2026, 7, 2))
    };
    let quiet = capture(store, thought(&a, "the couch needs a leg fixed", None)).await;
    // Everything written after this moment is inside the window.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let cutoff = jiff::Timestamp::now();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let first = capture(
        store,
        thought(&b, "the filter is in the hall", Some(cutoff)),
    )
    .await;
    let second = capture(
        store,
        thought(&c, "the furnace is in the cellar", Some(cutoff)),
    )
    .await;
    let touch = |aged_before| FactPatch {
        aged_before,
        session: Some("keeper".to_string()),
        ..Default::default()
    };

    // The room is full of live thoughts and the old one is outside the count.
    let refused = store
        .update_fact(&quiet.address(), touch(Some(cutoff)), &other_caller())
        .await
        .expect_err("a full room refuses the quiet thought back");
    match refused {
        MemoryError::RoomFull {
            live,
            capacity,
            aged_out,
            ..
        } => {
            assert_eq!(live, 2, "the room as it stands is the two live thoughts");
            assert_eq!(capacity, 2);
            assert_eq!(
                aged_out, 0,
                "the thought being touched is not its own neighbour"
            );
        }
        other => panic!("expected RoomFull, got {other:?}"),
    }

    // A live thought is never judged: keeping it in the full room lands.
    store
        .update_fact(&first.address(), touch(Some(cutoff)), &other_caller())
        .await
        .expect("a live thought is kept in a full room")
        .written()
        .expect("not blocked");

    // With a slot free the same touch lands, and nothing was archived by ageing.
    store
        .update_fact(
            &second.address(),
            FactPatch {
                status: Some(FactStatus::Archived),
                details: Some("the furnace was moved".into()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("a live thought is archived")
        .written()
        .expect("not blocked");
    store
        .update_fact(&quiet.address(), touch(Some(cutoff)), &other_caller())
        .await
        .expect("a free slot takes the quiet thought back")
        .written()
        .expect("not blocked");
    let after = store.recall(&bot).await.expect("recall ok");
    assert_eq!(
        after.iter().find(|f| f.id == quiet.id).map(|f| f.status),
        Some(FactStatus::Active),
        "the quiet thought was never archived"
    );
}

/// 🚨 **An archived thought stops occupying a slot the moment it is
/// archived** — proven on its own, not assumed from the status filter a
/// capacity check happens to also use. An ordinary `update_fact` archive,
/// with no drop involved at all, is what frees the slot here.
pub async fn an_archived_thought_frees_its_slot<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-thought-archive".into());
    let a = EntityId("thing:jukebox".into());
    let b = EntityId("thing:battery".into());
    ensure(store, &bot).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 8, 1))
        }),
    )
    .await;
    let only = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, a.clone())),
            ..NewFact::about(bot.clone(), "the jukebox needs a needle", date(2026, 8, 2))
        },
    )
    .await;

    ensure(store, &b).await;
    store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            ..NewFact::about(bot.clone(), "the kettle is descaling", date(2026, 8, 3))
        })
        .await
        .expect_err("the one slot is already taken");

    // Archived the ORDINARY way — no drop, no capacity write involved.
    edit(
        store,
        &only.address(),
        FactPatch {
            status: Some(FactStatus::Archived),
            details: Some("fixed".into()),
            ..Default::default()
        },
    )
    .await;

    // The slot is free now, with no drop named.
    let landed = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, b.clone())),
            ..NewFact::about(bot.clone(), "the kettle is descaling", date(2026, 8, 3))
        },
    )
    .await;
    assert_eq!(landed.content, "the kettle is descaling");
}

/// 🚨 **A dropped thought's edge survives the drop under the pointer's
/// permanent id, not under whatever it was called at the moment of the
/// drop.** An edge's object is stored as the badge it wears, never the
/// handle it answers to today (rule 268) — that is what makes a later
/// rename harmless everywhere else, and archiving a thought through the
/// capacity gate is an ordinary write like any other and must keep the
/// same promise. The pointer is renamed TWICE: once before the drop, so a
/// naive fix that merely stores whatever the room happened to serve would
/// still show the right name by coincidence, and once after, which only a
/// genuinely permanent id survives.
pub async fn a_dropped_thoughts_edge_survives_the_pointers_own_rename<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-thought-rename".into());
    let pointer_v1 = EntityId("thing:contract-thought-pointer-v1".into());
    let pointer_v2 = EntityId("thing:contract-thought-pointer-v2".into());
    let pointer_v3 = EntityId("thing:contract-thought-pointer-v3".into());
    let other = EntityId("thing:contract-thought-other-pointer".into());
    ensure(store, &bot).await;
    ensure(store, &pointer_v1).await;
    ensure(store, &other).await;

    capture(
        store,
        state(NewFact {
            fields: [(THOUGHT_CAPACITY.to_string(), "1".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(bot.clone(), "capacity is one", date(2026, 9, 1))
        }),
    )
    .await;
    let dropped = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, pointer_v1.clone())),
            ..NewFact::about(bot.clone(), "the pointer needs attention", date(2026, 9, 2))
        },
    )
    .await;

    // Renamed BEFORE the drop — a fix that merely carried the room's own
    // served value forward would already show this name, coincidentally.
    store
        .rename_entity(
            &pointer_v1,
            &pointer_v2,
            None,
            date(2026, 9, 3),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("rename ok")
        .written()
        .expect("the guard must not block the rename");

    store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, other.clone())),
            drop: Some(dropped.address()),
            drop_because: Some("moved on".into()),
            ..NewFact::about(bot.clone(), "a second thought", date(2026, 9, 4))
        })
        .await
        .expect("capture should succeed")
        .written()
        .expect("the guard must not block a write that names a valid drop");

    // Renamed AGAIN, AFTER the drop — only a permanent id, never a handle
    // the drop happened to see, survives this one.
    store
        .rename_entity(
            &pointer_v2,
            &pointer_v3,
            None,
            date(2026, 9, 5),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("rename ok")
        .written()
        .expect("the guard must not block the second rename");

    let after = store.recall(&bot).await.expect("recall ok");
    let archived = after
        .iter()
        .find(|f| f.id == dropped.id)
        .expect("the dropped thought is still there, archived");
    assert_eq!(archived.status, FactStatus::Archived, "{archived:?}");
    assert_eq!(
        archived.edge.as_ref().map(|e| &e.object),
        Some(&pointer_v3),
        "the dropped thought's own edge must resolve to the pointer's CURRENT name, through \
         both renames — not the name the drop happened to see: {archived:?}"
    );
}

/// 🚨 **Reading a bot's own thoughts must never touch one.** A thought is an
/// ordinary claim on a bot's own handle drawing a `connection` edge at its
/// pointer — no new field, no new shape. What a future aging pass needs is
/// that a claim's own write history (`claim_history`'s `written_at`, stamped
/// by the store at the append, never copied off the claim) tells a real
/// re-assertion from one that never happened — and that a READ can never be
/// mistaken for one. If a read ever re-stamped a claim, a boot that merely
/// looks at a bot's thoughts would touch all of them, nothing would ever age,
/// and the whole mechanism would be a no-op that looks like it works. This
/// reads the same claim's history twice, around two ordinary reads of the
/// bot, and asserts nothing about it moved — not the count of writes, not the
/// moment of the newest one.
pub async fn reading_a_bots_thoughts_never_touches_their_history<M: Memory>(store: &M) {
    let bot = EntityId("bot:contract-thought-touch".into());
    let pointer = EntityId("thing:jukebox".into());
    let thought = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Connection, pointer.clone())),
            ..NewFact::about(
                bot.clone(),
                "the jukebox needs a new needle",
                date(2026, 7, 1),
            )
        },
    )
    .await;
    let address = thought.address();

    let before = store
        .claim_history(&address)
        .await
        .expect("the claim's history reads");

    // "Reading the room" — twice, the way a boot or a search would.
    store.recall(&bot).await.expect("recall ok");
    store.recall(&bot).await.expect("recall ok");

    let after = store
        .claim_history(&address)
        .await
        .expect("the claim's history reads");
    assert_eq!(
        after.len(),
        before.len(),
        "a read appended a write to a claim nobody asked to change: {after:?}"
    );
    assert_eq!(
        after.last().map(|w| w.written_at),
        before.last().map(|w| w.written_at),
        "a read moved the newest write's own moment, which only a real write may do: {after:?}"
    );
}

/// Every shape survives the trip, each with an object of the kind it requires.
pub async fn every_edge_shape_reads_back<M: Memory>(store: &M) {
    let shapes = [
        (EdgeShape::Location, EntityKind::PLACE),
        (EdgeShape::Membership, EntityKind::ORG),
        (EdgeShape::Attendance, EntityKind::EVENT),
        (EdgeShape::About, EntityKind::TOPIC),
    ];
    for (shape, kind) in shapes {
        let subject = EntityId::person(format!("contract-shape-{shape}"));
        let object = EntityId::new(kind, format!("contract-object-{shape}"));
        let captured = capture(
            store,
            NewFact {
                edge: Some(Edge::new(shape, object.clone())),
                ..NewFact::about(
                    subject.clone(),
                    format!("a {shape} claim"),
                    date(2026, 7, 1),
                )
            },
        )
        .await;
        let seen = read_back(store, &subject, &captured.id).await;
        assert_eq!(
            seen.edge,
            Some(Edge::new(shape, object)),
            "the {shape} edge must read back"
        );
    }
}

/// Nothing was recorded for `subject`: either its page reads empty or the
/// entity never came to exist at all — both prove a refused write did not
/// land. (Recalling a nonexistent entity is a miss by contract, so a spec
/// probing a subject it never ensured accepts the miss as its proof.)
async fn assert_nothing_recorded<M: Memory>(store: &M, subject: &EntityId) {
    match store.recall(subject).await {
        Ok(facts) => assert!(facts.is_empty(), "nothing must be written: {facts:?}"),
        Err(MemoryError::UnknownEntity { .. }) => {}
        Err(other) => panic!("unexpected recall error: {other:?}"),
    }
}

/// An object of the wrong kind for its shape is refused outright, and the
/// fact does not land either — the edge is part of the write, not a garnish.
pub async fn a_wrong_kind_edge_object_is_refused<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-miskinded");
    let err = store
        .capture(NewFact {
            // A `location` must point at a place; this one points at a person.
            edge: Some(Edge::new(
                EdgeShape::Location,
                EntityId::person("person:contract-alpha"),
            )),
            ..NewFact::about(subject.clone(), "should never be stored", date(2026, 7, 1))
        })
        .await
        .expect_err("a wrong-kind edge object must be refused");
    assert!(matches!(err, MemoryError::InvalidEdge(_)), "got {err:?}");
    assert_nothing_recorded(store, &subject).await;
}

/// The **object is screened by the write guard exactly as a subject is.** A
/// typo'd object is where ask-across quietly rots: the edge points at a node
/// nobody else references, so the walk comes back empty and nothing looks
/// wrong. It comes back as candidates instead, and nothing is written.
pub async fn an_edge_object_is_screened_by_the_guard<M: Memory>(store: &M) {
    let object = EntityId("place:contract-shelbyville".into());
    add(
        store,
        NewEntity::new(object.clone(), "Shelbyville", "user-named"),
    )
    .await;

    let subject = EntityId::person("person:contract-edge-guarded");
    // The subject faces the gate too, so it is provisioned first: this spec
    // is about the object, and the guard reports the first handle it stops.
    add(
        store,
        NewEntity::new(subject.clone(), "Edge Guarded", "user-named"),
    )
    .await;

    let typo = EntityId("place:contract-shelbyvlle".into());
    let outcome = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Location, typo.clone())),
            ..NewFact::about(subject.clone(), "should not land yet", date(2026, 7, 1))
        })
        .await
        .expect("the call itself succeeds; the guard answers in the result");
    let Guarded::Blocked {
        attempted,
        candidates,
    } = outcome
    else {
        panic!("a near-miss edge object must be reported");
    };
    assert_eq!(attempted, typo, "the guard names the handle it stopped");
    assert!(
        candidates.iter().any(|m| m.handle == object),
        "the guard must name the place it suspects: {candidates:?}"
    );
    assert_nothing_recorded(store, &subject).await;

    // Confirming the existing object is the ordinary path out.
    let landed = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Location, object.clone())),
            ..NewFact::about(subject.clone(), "now it lands", date(2026, 7, 1))
        },
    )
    .await;
    assert_eq!(landed.edge.map(|e| e.object), Some(object));
}

/// **`update_fact` sets and clears a field, and the store keeps both
/// moves.**
///
/// A contract case rather than a domain one, because the claim is about
/// STORAGE: the patch is applied to a record in memory either way, and only
/// a real store can say that a cleared key left the rows under the fact
/// rather than lingering there to be read back on the next call.
pub async fn update_fact_sets_and_clears_a_field<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-field-edit");
    let captured = capture(
        store,
        NewFact {
            fields: [
                ("cost".to_string(), "40".to_string()),
                ("done_on".to_string(), "2026-04-18".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(subject.clone(), "the annual service", date(2026, 7, 1))
        },
    )
    .await;

    let edited = edit(
        store,
        &captured.address(),
        FactPatch {
            fields: [("cost".to_string(), "45".to_string())]
                .into_iter()
                .collect(),
            clear_fields: vec!["done_on".to_string()],
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        edited.fields,
        [("cost".to_string(), "45".to_string())]
            .into_iter()
            .collect(),
        "the key named is rewritten and the key cleared is gone"
    );

    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(
        seen.fields.get("cost").map(String::as_str),
        Some("45"),
        "the new value is on the read path"
    );
    assert!(
        !seen.fields.contains_key("done_on"),
        "…and the cleared key did not survive the store: {seen:?}"
    );
}

/// **A thing says when the store took in what it holds.** Each held key carries
/// the moment of the write holding its value, and the thing carries the newest
/// moment of any write on it.
///
/// A key rewritten later carries the later moment; a key left alone keeps the
/// first. A claim with no fields, a claim moved past, and an edit to the thing's
/// own row each move the newest moment and move no key's. A thing nobody wrote
/// a key on has no key ages, and a thing that does not exist is a miss and not
/// an empty answer.
pub async fn field_ages_say_when_each_key_was_taken_in_and_when_anything_was<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-ages");
    let first = capture(
        store,
        state(NewFact {
            fields: [
                ("colour".to_string(), "red".to_string()),
                ("size".to_string(), "big".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(subject.clone(), "the first look", date(2026, 7, 1))
        }),
    )
    .await;
    let before = store
        .field_ages(&subject)
        .await
        .expect("a thing that exists has ages");
    let colour_then = *before.keys.get("colour").expect("colour was stamped");
    let size_then = *before.keys.get("size").expect("size was stamped");

    // A key rewritten later: the later moment. The other keeps the first.
    capture(
        store,
        state(NewFact {
            fields: [("colour".to_string(), "blue".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "repainted", date(2026, 7, 2))
        }),
    )
    .await;
    let after = store.field_ages(&subject).await.expect("ages read");
    assert!(
        after.keys["colour"] > colour_then,
        "the rewritten key kept its first moment: {after:?}"
    );
    assert_eq!(
        after.keys["size"], size_then,
        "a key nobody touched changed its moment: {after:?}"
    );
    let newest = after.newest.expect("the thing was written");
    assert!(newest >= after.keys["colour"], "{after:?}");

    // A claim with no fields moves the newest moment and no key's.
    capture(
        store,
        NewFact::about(
            subject.clone(),
            "nothing to do with the keys",
            date(2026, 7, 3),
        ),
    )
    .await;
    let plain = store.field_ages(&subject).await.expect("ages read");
    assert!(plain.newest > after.newest, "{plain:?}");
    assert_eq!(plain.keys, after.keys, "a plain claim moved a key");

    // A claim moved past still counts: the store learned something.
    edit(
        store,
        &first.address(),
        FactPatch {
            status: Some(FactStatus::Archived),
            ..Default::default()
        },
    )
    .await;
    let archived = store.field_ages(&subject).await.expect("ages read");
    assert!(archived.newest > plain.newest, "{archived:?}");

    // An edit to the thing's own row counts too.
    store
        .update_entity(
            &subject,
            EntityPatch {
                crm: Some("kanban:ages".into()),
                ..Default::default()
            },
        )
        .await
        .expect("the row is edited");
    let edited = store.field_ages(&subject).await.expect("ages read");
    assert!(edited.newest > archived.newest, "{edited:?}");

    // An edit that writes a claim sets its keys as a capture does: the key it
    // set takes the later moment. Read straight after an ages read, so a store
    // that serves ages from a cache has to have dropped it on this verb too.
    store
        .update_entity_with_claim(
            &subject,
            EntityPatch::default(),
            state(NewFact {
                fields: [("colour".to_string(), "green".to_string())]
                    .into_iter()
                    .collect(),
                ..NewFact::about(subject.clone(), "repainted again", date(2026, 7, 4))
            }),
        )
        .await
        .expect("the call answers")
        .written()
        .expect("nothing blocks it");
    let repainted = store.field_ages(&subject).await.expect("ages read");
    assert!(
        repainted.keys["colour"] > edited.keys["colour"],
        "the key the edit set kept its old moment: {repainted:?}"
    );
    assert!(repainted.newest > edited.newest, "{repainted:?}");

    // A thing with no keys has no key ages, and a thing that is not there is a
    // miss.
    let bare = EntityId::person("person:contract-blank-slate");
    add(
        store,
        NewEntity::new(bare.clone(), "Blank Slate", "user-named"),
    )
    .await;
    let none = store.field_ages(&bare).await.expect("a bare thing reads");
    assert!(none.keys.is_empty(), "{none:?}");
    let missing = store
        .field_ages(&EntityId::person("person:contract-never-made"))
        .await
        .expect_err("a thing nobody made is a miss");
    assert!(
        matches!(missing, MemoryError::UnknownEntity { .. }),
        "{missing:?}"
    );
}

/// **A thing is born with the engine's own records, in the act that makes it.** The
/// first claim carries a record beside it ([`NewFact::also_written`]); both land
/// with the thing, and the key the record sets reaches the thing while the caller's
/// claim carries none. The refusals: a record about another thing makes nothing, and
/// no write but a creation takes the list.
pub async fn a_creation_writes_the_records_beside_its_first_claim_in_one_act<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-alongside");
    let record = NewFact {
        fields: [("kept".to_string(), "by the engine".to_string())]
            .into_iter()
            .collect(),
        sets: ["kept".to_string()].into_iter().collect(),
        ..NewFact::about(subject.clone(), "the engine keeps this", date(2026, 7, 1))
    };
    let first = NewFact {
        also_written: vec![record.clone()],
        ..NewFact::about(
            subject.clone(),
            "the caller's first claim",
            date(2026, 7, 1),
        )
    };
    let landed = store
        .add_entity_with_first_claim(
            NewEntity::new(subject.clone(), "Contract Alongside", "user-named"),
            first,
        )
        .await
        .expect("the creation answers")
        .written()
        .expect("nothing blocks it");
    assert_eq!(landed.1.content, "the caller's first claim");
    let held = store.recall(&subject).await.expect("the thing reads");
    assert_eq!(
        held.len(),
        2,
        "the claim and the record both landed: {held:?}"
    );
    let callers = held
        .iter()
        .find(|fact| fact.content == "the caller's first claim")
        .expect("the caller's claim is there");
    assert!(
        !callers.fields.contains_key("kept"),
        "the caller's claim carries the record's key: {callers:?}"
    );
    let fields = store.fields(&subject).await.expect("the fields read");
    assert_eq!(
        fields.get("kept").map(String::as_str),
        Some("by the engine")
    );

    // A record about another thing makes nothing.
    let other = EntityId::person("person:contract-alongside-refused");
    let wrong = NewFact {
        also_written: vec![NewFact::about(
            subject.clone(),
            "not about it",
            date(2026, 7, 1),
        )],
        ..NewFact::about(other.clone(), "a claim", date(2026, 7, 1))
    };
    assert!(
        store
            .add_entity_with_first_claim(
                NewEntity::new(other.clone(), "Contract Alongside Refused", "user-named"),
                wrong,
            )
            .await
            .is_err()
    );
    assert!(
        matches!(
            store.recall(&other).await,
            Err(MemoryError::UnknownEntity { .. })
        ),
        "a refused creation made the thing"
    );

    // No write but a creation takes the list.
    let stray = NewFact {
        also_written: vec![record],
        ..NewFact::about(subject.clone(), "a capture with a list", date(2026, 7, 2))
    };
    assert!(
        matches!(store.capture(stray).await, Err(MemoryError::InvalidFact(_))),
        "a capture took records written in the same act"
    );
}

/// TEMPORARY(9.3.5) kept witness: W per assembly of `newest` (fake, Dolt ages, Dolt boot reads).
/// **A write of jojobot's own bookkeeping is no change of the thing.** The record
/// of the release notes a bot was told is written at start and rewritten at every
/// start that sends a note; if it counted, every bot would come back to defrag's
/// queue, and its `as_of` would move, at each deploy. Writing the record, and
/// rewriting it, leave the newest moment as it was. The pair: a claim of the
/// thing's own, written after the record, moves it.
pub async fn a_bookkeeping_write_is_no_change_of_the_thing<M: Memory>(store: &M) {
    use crate::memory::RELEASE_NOTES_TOLD;
    use crate::memory::capacity::{ENGINE_RECORD, RELEASE_NOTES_RECORD};
    let subject = EntityId::person("person:contract-bookkept");
    capture(
        store,
        state(NewFact {
            fields: [("colour".to_string(), "red".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "the first look", date(2026, 7, 1))
        }),
    )
    .await;
    let before = store.field_ages(&subject).await.expect("ages read");
    let newest = before.newest.expect("the thing was written");

    // The record is written: no change.
    let ledger = capture(
        store,
        NewFact {
            fields: [
                (ENGINE_RECORD.to_string(), RELEASE_NOTES_RECORD.to_string()),
                (RELEASE_NOTES_TOLD.to_string(), "first".to_string()),
            ]
            .into_iter()
            .collect(),
            sets: [RELEASE_NOTES_TOLD.to_string()].into_iter().collect(),
            ..NewFact::about(
                subject.clone(),
                "what this thing was told",
                date(2026, 7, 2),
            )
        },
    )
    .await;
    let written = store.field_ages(&subject).await.expect("ages read");
    assert_eq!(
        written.newest,
        Some(newest),
        "writing the record counted: {written:?}"
    );

    // The record is rewritten: no change.
    edit(
        store,
        &ledger.address(),
        FactPatch {
            fields: [(RELEASE_NOTES_TOLD.to_string(), "first, second".to_string())]
                .into_iter()
                .collect(),
            sets: [RELEASE_NOTES_TOLD.to_string()].into_iter().collect(),
            ..Default::default()
        },
    )
    .await;
    let rewritten = store.field_ages(&subject).await.expect("ages read");
    assert_eq!(
        rewritten.newest,
        Some(newest),
        "rewriting the record counted: {rewritten:?}"
    );

    // The pair: a claim of the thing's own is a change.
    capture(
        store,
        NewFact::about(subject.clone(), "repainted", date(2026, 7, 3)),
    )
    .await;
    let changed = store.field_ages(&subject).await.expect("ages read");
    assert!(changed.newest > Some(newest), "{changed:?}");
}

/// **A key written a hundred times holds one value and counts a hundred.**
///
/// The two questions the substrate exists to answer with one body of data.
/// Nobody wants the hundred sittings when they ask what the count is now;
/// one time in a hundred they want every one of them, with its date and the
/// record it arrived in.
///
/// **The address is the thing and the key.** Every sitting here is a record
/// of its own with an id of its own, so a history hanging off a record's id
/// would return a hundred histories of length one — which is the same
/// firehose the caller already had, and counts nothing.
pub async fn a_key_written_many_times_holds_one_value_and_counts<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-counted");
    let key = "donuts_eaten";
    let written = 100;
    for nth in 1..=written {
        capture(
            store,
            state(NewFact {
                fields: [(key.to_string(), nth.to_string())].into_iter().collect(),
                ..NewFact::about(subject.clone(), format!("ate one, number {nth}"), {
                    date(2026, 7, 1)
                })
            }),
        )
        .await;
    }

    assert_eq!(
        store
            .fields(&subject)
            .await
            .expect("the fields of a thing should succeed")
            .get(key)
            .map(String::as_str),
        Some(written.to_string().as_str()),
        "the ordinary read is current truth: the newest write, and one value"
    );

    let history = store
        .history(&subject, key)
        .await
        .expect("history should succeed");
    assert_eq!(
        history.len(),
        written,
        "the count of the writes IS the answer to how many times"
    );
    assert_eq!(
        history.first().map(|w| w.value.as_deref()),
        Some(Some("1")),
        "oldest first: {:?}",
        history.first()
    );
    assert_eq!(
        history.last().map(|w| w.value.as_deref()),
        Some(Some(written.to_string().as_str())),
        "…and the newest last"
    );
    assert!(
        history
            .iter()
            .all(|w| w.recorded_at == date(2026, 7, 1) && w.status == FactStatus::Active),
        "every write says when it happened and what became of the record that carried it"
    );
    // Each write names the record it arrived in, and the addresses differ:
    // that is what makes the history worth having rather than a list of
    // values, and what proves the writes were not gathered off one row.
    let records: std::collections::BTreeSet<String> =
        history.iter().map(|w| w.fact.to_string()).collect();
    assert_eq!(
        records.len(),
        written,
        "each sitting is its own record and the history says which"
    );
}

/// **A key declared a counter reads back as the total of its writes, and
/// the writes are all still there.**
///
/// The declaration is what buys it, so this asserts the fold both ways in
/// one case: the counter adds, and an undeclared key written the same
/// number of times on the same thing still takes its newest write. A case
/// that only looked at the counter would pass on a store that sums every
/// number it holds.
///
/// It also reads the declaration back, because the fold travels through the
/// store's own type rows: a store that dropped the column would keep every
/// key on newest-wins and give no other sign of it.
pub async fn a_counter_totals_its_writes_and_keeps_them<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-totalled");
    store
        .declare_type(
            crate::memory::types::DeclaredType::new(
                "contract-snacking",
                vec![
                    crate::memory::types::Field::summing("donuts").needed(),
                    crate::memory::types::Field::required(
                        "mood",
                        crate::memory::types::ValueType::Text,
                    ),
                ],
            ),
            None,
        )
        .await
        .expect("declaring a type should succeed");
    assert_eq!(
        store
            .declared_types()
            .await
            .expect("the roster reads")
            .iter()
            .find(|t| t.name == "contract-snacking")
            .and_then(|t| t.field("donuts"))
            .map(|f| f.folds),
        Some(crate::memory::types::Fold::Sum),
        "the fold survives the store, or nothing below is about a counter"
    );

    for (nth, mood) in [(1, "hopeful"), (2, "content"), (3, "queasy")] {
        capture(
            store,
            state(NewFact {
                fields: [
                    ("donuts".to_string(), "1".to_string()),
                    ("mood".to_string(), mood.to_string()),
                ]
                .into_iter()
                .collect(),
                ..NewFact::about(
                    subject.clone(),
                    format!("a donut, number {nth}"),
                    date(2026, 7, 1),
                )
            }),
        )
        .await;
    }

    let held = store
        .fields(&subject)
        .await
        .expect("the fields of a thing should succeed");
    assert_eq!(
        held.get("donuts").map(String::as_str),
        Some("3"),
        "three writes of one add up: {held:?}"
    );
    assert_eq!(
        held.get("mood").map(String::as_str),
        Some("queasy"),
        "and the key nobody declared a counter takes its newest write: {held:?}"
    );

    let history = store
        .history(&subject, "donuts")
        .await
        .expect("history should succeed");
    assert_eq!(
        history
            .iter()
            .map(|w| w.value.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("1"), Some("1"), Some("1")],
        "the projection adds them up and the substrate keeps each one: {history:?}"
    );
}

/// **An edit appends; the value it replaced stays readable.**
///
/// Fix-the-source is the surface — the record reads back changed, with no
/// second copy beside it — and underneath, the write that put the old value
/// there is still a write that happened. Both halves in one case: the
/// projection alone passes on a store that overwrites, and the history
/// alone passes on one that never projects.
pub async fn an_edit_appends_and_the_value_it_replaced_stays_in_the_history<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-appended");
    let captured = capture(
        store,
        state(NewFact {
            fields: [("cost".to_string(), "40".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "the annual service", date(2026, 4, 18))
        }),
    )
    .await;
    edit(
        store,
        &captured.address(),
        state_patch(FactPatch {
            fields: [("cost".to_string(), "45".to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        }),
    )
    .await;

    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(
        seen.fields.get("cost").map(String::as_str),
        Some("45"),
        "the record reads back edited, which is the surface"
    );

    let history = store
        .history(&subject, "cost")
        .await
        .expect("history should succeed");
    assert_eq!(
        history
            .iter()
            .map(|w| w.value.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("40"), Some("45")],
        "both writes are there, oldest first: {history:?}"
    );
    assert!(
        history.iter().all(|w| w.fact == captured.address()),
        "an edit is a write on the record it edited"
    );
}

/// **Clearing a key is a write, not a removal.**
///
/// The key stops being current — the record reads back without it — and the
/// writes that put it there are still in its history, with the clear itself
/// recorded as the write that took it off. Nothing is deleted from the
/// substrate, which is the same one-way rule retraction runs on.
pub async fn clearing_a_key_leaves_its_writes_behind<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-cleared");
    let captured = capture(
        store,
        state(NewFact {
            fields: [("done_on".to_string(), "2026-04-18".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "the annual service", date(2026, 4, 18))
        }),
    )
    .await;
    edit(
        store,
        &captured.address(),
        FactPatch {
            clear_fields: vec!["done_on".to_string()],
            ..Default::default()
        },
    )
    .await;

    let seen = read_back(store, &subject, &captured.id).await;
    assert!(
        !seen.fields.contains_key("done_on"),
        "the cleared key is not current truth any more: {seen:?}"
    );
    let history = store
        .history(&subject, "done_on")
        .await
        .expect("history should succeed");
    assert_eq!(
        history
            .iter()
            .map(|w| w.value.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("2026-04-18"), None],
        "the write that set it and the write that took it off, in that order: {history:?}"
    );
}

/// 🚨 **A correction leaves what it replaced readable, and a claim nobody
/// corrected has ONE write.**
///
/// Edit-in-place is the surface: the record reads back changed, with no
/// second copy beside it. Underneath, every write of the claim is kept, so
/// a session can tell a claim nobody ever made from one somebody made and
/// corrected.
///
/// ⚠️ **The negative is what gives it meaning.** A store that returned a
/// chain for everything would satisfy the positive and say nothing, and it
/// is what a reader would meet on every claim they ever looked at.
///
/// **The whole claim is versioned, not its words.** A correction that
/// promotes a guess to the operator's own word is a write like any other,
/// so the provenance of the earlier write is asserted here too.
pub async fn a_correction_keeps_what_the_claim_used_to_say<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-corrected");
    let corrected = capture(
        store,
        NewFact {
            provenance: Provenance::Inference,
            ..NewFact::about(subject.clone(), "was at the fair", date(2026, 4, 18))
        },
    )
    .await;
    let untouched = capture(
        store,
        NewFact::about(subject.clone(), "walked home afterwards", date(2026, 4, 18)),
    )
    .await;

    store
        .update_fact(
            &corrected.address(),
            FactPatch {
                content: Some("was never at the fair".into()),
                // The operator's own word, so the correction promotes the
                // claim — which is the second thing a write versions.
                provenance: Some(Provenance::Testimony),
                confirmed_by_user: true,
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact should succeed")
        .written()
        .expect("the guard waves it through");

    let chain = store
        .claim_history(&corrected.address())
        .await
        .expect("claim_history should succeed");
    assert_eq!(
        chain
            .iter()
            .map(|write| write.content.as_str())
            .collect::<Vec<_>>(),
        vec!["was at the fair", "was never at the fair"],
        "oldest first: the words the correction replaced are gone: {chain:?}"
    );
    assert_eq!(
        chain.iter().map(|write| write.ordinal).collect::<Vec<_>>(),
        vec![1, 2],
        "the order is what the substrate knows in place of a moment: {chain:?}"
    );
    assert_eq!(
        chain
            .iter()
            .map(|write| write.provenance)
            .collect::<Vec<_>>(),
        vec![Provenance::Inference, Provenance::Testimony],
        "the whole claim is versioned, so a promoted guess reads as one: {chain:?}"
    );

    // **The claim itself is what its newest write says**, which is the
    // half that keeps the surface edit-in-place.
    let read = store
        .recall(&subject)
        .await
        .expect("recall should succeed")
        .into_iter()
        .find(|f| f.id == corrected.id)
        .expect("the corrected claim is still there");
    assert_eq!(read.content, "was never at the fair");

    // ⚠️ **The negative.**
    let alone = store
        .claim_history(&untouched.address())
        .await
        .expect("claim_history should succeed");
    assert_eq!(
        alone.len(),
        1,
        "a claim nobody corrected carries a chain, so every claim a reader meets would:              {alone:?}"
    );
    assert_eq!(alone[0].content, "walked home afterwards");
}

/// 🚨 **Each write of a claim records the moment IT happened.**
///
/// Every write row used to copy the claim's own first-recorded moment, so
/// a claim corrected three times reported three writes at one instant.
/// The history is readable now, and a reader takes a field at face value:
/// it read as *these happened at once*, which is false, where saying
/// nothing would have been true. **A wrong field is worse than an absent
/// one.**
///
/// ⚠️ **The negative is load-bearing**: the claim's own first-recorded
/// moment is NOT disturbed by a later write. A caller asking when jojobot
/// took a record in is asking a real question, and this must not answer it
/// with the day somebody corrected the wording.
pub async fn each_write_of_a_claim_records_its_own_moment<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-stamped");
    let claim = capture(
        store,
        NewFact::about(subject.clone(), "was at the fair", date(2026, 4, 18)),
    )
    .await;
    let taken_in = claim
        .inserted_at
        .expect("a store stamps when it took the record in");

    store
        .update_fact(
            &claim.address(),
            FactPatch {
                content: Some("was never at the fair".into()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("update_fact should succeed")
        .written()
        .expect("the guard waves it through");

    let chain = store
        .claim_history(&claim.address())
        .await
        .expect("claim_history should succeed");
    let moments: Vec<_> = chain.iter().map(|write| write.written_at).collect();
    assert!(
        moments.iter().all(Option::is_some),
        "a write does not say when it happened: {chain:?}"
    );
    assert!(
        moments[0] < moments[1],
        "both writes report one moment, so a chain reads as corrections made at once: \
         {chain:?}"
    );

    // ⚠️ **The claim's own moment is untouched.** It says when jojobot took
    // the record in, and a correction is not that.
    let read = store
        .recall(&subject)
        .await
        .expect("recall should succeed")
        .into_iter()
        .find(|f| f.id == claim.id)
        .expect("the claim is still there");
    assert_eq!(
        read.inserted_at,
        Some(taken_in),
        "the edit re-stamped when jojobot first took the record in",
    );
}

/// **A record nobody wrote is a miss, and a handle nobody created is an
/// entity miss** — the two nothings, and the positive they rest on.
///
/// A claim that stands has at least one write, so there is no such thing
/// here as a record with an empty chain: an empty answer would be a store
/// whose substrate was never filled, and reporting it as "this record says
/// nothing" would hide that.
pub async fn claim_history_of_no_record_is_a_miss_and_of_no_entity_is_an_entity_miss<M: Memory>(
    store: &M,
) {
    let subject = EntityId::person("person:contract-chainless");
    let written = capture(
        store,
        NewFact::about(subject.clone(), "was at the yard", date(2026, 4, 18)),
    )
    .await;
    assert_eq!(
        store
            .claim_history(&written.address())
            .await
            .expect("claim_history should succeed")
            .len(),
        1,
        "the record that was written comes back — the positive the absences rest on"
    );

    let no_record = store
        .claim_history(&FactAddress::new(subject.clone(), FactId("f404".into())))
        .await;
    assert!(
        matches!(no_record, Err(MemoryError::UnknownFact { .. })),
        "a record nobody wrote is a miss, exactly as an edit of one answers: {no_record:?}"
    );
    let no_entity = store
        .claim_history(&FactAddress::new(
            EntityId::person("person:contract-no-such-chain"),
            FactId("f1".into()),
        ))
        .await;
    assert!(
        matches!(no_entity, Err(MemoryError::UnknownEntity { .. })),
        "a handle that names nothing is an entity miss, not a record one: {no_entity:?}"
    );
}

/// **A key nobody wrote is an empty history; an entity nobody created is a
/// miss.**
///
/// The two nothings a caller has to tell apart, and the positive they rest
/// on: an empty list means the thing is there and nothing was recorded
/// under that key, which is a different instruction from "that handle is
/// wrong".
pub async fn history_of_an_unwritten_key_is_empty_and_of_no_entity_is_a_miss<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-unwritten");
    capture(
        store,
        state(NewFact {
            fields: [("weight".to_string(), "11".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "weighed at the yard", date(2026, 4, 18))
        }),
    )
    .await;

    assert_eq!(
        store
            .history(&subject, "weight")
            .await
            .expect("history should succeed")
            .len(),
        1,
        "the key that was written comes back — the positive the absences rest on"
    );
    assert!(
        store
            .history(&subject, "height")
            .await
            .expect("a key nobody wrote is an answer, not a failure")
            .is_empty(),
        "nothing was recorded under that key, and the thing is still there"
    );
    let missed = store
        .history(&EntityId::person("person:contract-no-such"), "weight")
        .await;
    assert!(
        matches!(missed, Err(MemoryError::UnknownEntity { .. })),
        "a handle that names nothing is a miss, exactly as recall answers one: {missed:?}"
    );
}

/// `update_fact` attaches an edge to a fact that didn't have one — the
/// day-to-day path for an edge realized after the fact was captured.
pub async fn update_fact_attaches_an_edge<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-edge-later");
    let captured = capture(
        store,
        NewFact::about(subject.clone(), "was at the festival", date(2026, 7, 1)),
    )
    .await;
    assert_eq!(captured.edge, None);

    let edge = Edge::new(
        EdgeShape::Attendance,
        EntityId("event:contract-krusty-fest".into()),
    );
    let updated = edit(
        store,
        &captured.address(),
        FactPatch {
            edge: Some(edge.clone()),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(updated.edge.as_ref(), Some(&edge));
    assert_eq!(
        read_back(store, &subject, &captured.id).await.edge.as_ref(),
        Some(&edge),
        "the attached edge must be on the read path"
    );
}

/// **A record's fields survive capture through any store, and no label is
/// asked for.**
///
/// Every other spec for these fields in this workspace runs against
/// something that holds the record in memory, so all of them can pass while
/// the one store production actually writes to drops the bag on the floor.
/// That is not hypothetical: it is what the Outline adapter did — it built
/// its stored fact field by field and left the bag out, so a capture
/// answered with a record it had not written and a restart read back a
/// record with no fields.
///
/// **The read-back guard cannot catch this one**, which is why it needs a
/// spec of its own. Read-back compares what came back against what the
/// adapter *believed* it stored, so a write that drops the fields on both
/// halves passes its own invariant. The
/// comparison a dropped field cannot survive is against the CALLER's
/// record, and this is the only place that comparison is made.
pub async fn a_records_fields_survive_capture<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-evented");
    let touched = EntityId("place:contract-kiln-yard".into());
    ensure(store, &touched).await;

    let recorded: std::collections::BTreeMap<String, String> = [
        ("mood".to_string(), "delighted".to_string()),
        // A key no build has ever heard of, because the promise is that an
        // unknown field is kept as written rather than that known fields
        // survive.
        (
            "a-field-from-a-later-build".to_string(),
            "and its value".to_string(),
        ),
        // **The punctuation battery, and it is not decoration.** Every
        // character below was mangled by a real store at some point in this
        // record's short life: a space and an `=`, which a store rewrote
        // when it re-serialized the escapes around them, and a `~`, in
        // front of which a store INSERTED an escape of its own. A fake that
        // stores bytes verbatim finds none of this, which is why the battery
        // rides in the shared contract rather than in an adapter's own
        // tests.
        (
            "punctuation".to_string(),
            "a = b, c~d, <e> & \"f\" — 100% ünïcode".to_string(),
        ),
        // **The longest key a caller may write, and that is not
        // decoration.** A key crosses to a store as a column value, and
        // the column carrying it is part of a primary key — so keys do not
        // all cost the same, and a store that holds a short one can refuse
        // a long one on the write. A case that picks a short key answers
        // for short keys only. The fake keeps a map in memory and has no
        // cell to overflow, so it answers the same either way: only a
        // store can answer for this, which is why the key rides in the
        // contract both stores run.
        ("k".repeat(MAX_KEY_CHARS), "at the limit".to_string()),
    ]
    .into_iter()
    .collect();
    let captured = capture(
        store,
        NewFact {
            fields: recorded.clone(),
            refs: vec![touched.clone()],
            ..NewFact::about(
                subject.clone(),
                "the kiln was finally lit",
                date(2026, 7, 2),
            )
        },
    )
    .await;
    assert_eq!(
        captured.fields, recorded,
        "capture answered with fields it did not store"
    );

    let seen = read_back(store, &subject, &captured.id).await;
    assert_eq!(
        seen, captured,
        "the fields must survive read-back byte-identical"
    );
    assert_eq!(
        seen.fields, recorded,
        "…and they are what a later reader takes off the record"
    );
    assert_eq!(
        seen.refs,
        vec![touched],
        "the unnamed references survive with them"
    );
}

/// **An event's refs name entities, so the guard screens them too.**
///
/// The rule is not about edges, it is about naming: nothing a write
/// mentions is brought into being — or waved through unrecognized — as a
/// side effect of mentioning it. A store that screened the subject and the
/// edge object but not the refs would make the open hatch the one door on
/// this surface where naming a stranger is free, and the hatch is ungated
/// on its TYPE precisely so that everything else about it stays strict.
///
/// And it takes the whole write with it: a record is one write, so a ref
/// that cannot be resolved leaves no half-recorded fact behind.
pub async fn a_records_ref_is_screened_by_the_guard<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-ref-guarded");
    ensure(store, &subject).await;
    let stranger = EntityId::person("person:contract-nobody-created-this");

    let outcome = store
        .capture(NewFact {
            refs: vec![stranger.clone()],
            ..NewFact::about(subject.clone(), "should not land", date(2026, 7, 2))
        })
        .await
        .expect("the call itself succeeds; the guard answers in the result");
    let Guarded::Blocked { attempted, .. } = outcome else {
        panic!("a ref naming an entity nobody created must be blocked");
    };
    assert_eq!(attempted, stranger, "the guard names the handle it stopped");
    assert_nothing_recorded(store, &subject).await;
}

/// **The key jojobot writes itself is refused to a caller, not silently
/// eaten.**
///
/// `retracts` names the row a retraction takes back, and jojobot is the
/// only writer of it: a caller able to write that key could mark somebody
/// else's record taken back without going through the verb that decides
/// whether it may be.
///
/// **The spec belongs in the shared contract because the refusal is the
/// domain's**, so both stores answer for it: a rule one store enforces and
/// the other does not is a rule that holds until somebody switches stores.
pub async fn a_reserved_field_key_is_refused<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-reserved-key");
    ensure(store, &subject).await;

    let outcome = store
        .capture(NewFact {
            fields: [(
                "retracts".to_string(),
                "person:contract-someone-else#f1".to_string(),
            )]
            .into_iter()
            .collect(),
            ..NewFact::about(subject.clone(), "it happened", date(2026, 7, 3))
        })
        .await;
    assert!(
        matches!(outcome, Err(MemoryError::InvalidFact(_))),
        "a field named `retracts` must be refused rather than forging the marker \
         that says a record was taken back: {outcome:?}"
    );

    // **The refusal is served to the caller verbatim, so it teaches
    // whatever it says.** A record is a claim; whether this store keeps one
    // as a line in a table is the store's business and a word that stops
    // being true the day the product underneath is swapped. An agent taught
    // it has to unlearn a model rather than read a new sentence.
    let said = outcome.expect_err("refused above").to_string();
    assert!(
        said.contains("retracts"),
        "the refusal names the key it stopped, or the caller cannot act on it: {said}"
    );
    let word = |needle: &str| {
        said.split(|c: char| !c.is_alphanumeric())
            .any(|w| w.eq_ignore_ascii_case(needle))
    };
    assert!(
        !(word("row") || word("rows")),
        "the refusal calls the thing taken back a row, which is this store's furniture \
         rather than what a caller holds: {said}"
    );
    // **The noun on the thing taken back, not merely somewhere in the
    // sentence.** The refusal opens by saying what a record's fields are,
    // so a needle anywhere in the text is satisfied by that opening and
    // stays green while the clause at issue says anything at all — the fix
    // here is never deletion.
    assert!(
        said.contains("names the record"),
        "…and what the key names is a record, said where it is named: dropping the noun \
         costs the caller the only sentence that says what the key holds: {said}"
    );

    // …and the ordinary keys beside it are untouched, `type` and `ref`
    // included: those words belong to the edge grammar, not to a record's
    // own fields.
    let landed = capture(
        store,
        NewFact {
            fields: [
                ("kind".to_string(), "a value".to_string()),
                ("type".to_string(), "another".to_string()),
                ("ref".to_string(), "a third".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(subject.clone(), "it happened later", date(2026, 7, 4))
        },
    )
    .await;
    assert_eq!(
        landed.fields.get("kind").map(String::as_str),
        Some("a value")
    );
    assert_eq!(
        landed.fields.get("type").map(String::as_str),
        Some("another")
    );
    assert_eq!(
        landed.fields.get("ref").map(String::as_str),
        Some("a third")
    );
}

/// **Retraction: the record stays, marked, and the reason lands beside
/// it.** Nothing is removed — that is the no-delete rule, and it is what
/// makes this different from every store where taking something back means
/// losing the evidence that it was ever said.
pub async fn retracting_a_record_marks_it_and_records_why<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-retracted");
    let event = capture(
        store,
        NewFact::about(subject.clone(), "moved to the 14th", date(2026, 7, 3)),
    )
    .await;

    let taken_back = store
        .retract(
            &event.address(),
            Some("it was rebooked twice"),
            date(2026, 7, 4),
            &other_caller(),
            None,
        )
        .await
        .expect("retracting a record should succeed");

    // The row it names: same id, same words, same place.
    assert_eq!(taken_back.retracted.id, event.id);
    assert_eq!(taken_back.retracted.content, event.content);
    assert_eq!(taken_back.retracted.fields, event.fields);
    assert_eq!(
        taken_back.retracted.status,
        FactStatus::Archived,
        "the row is marked rather than removed"
    );

    // And the account of why, as a record of its own.
    assert_eq!(taken_back.record.content, "it was rebooked twice");
    assert_eq!(taken_back.record.recorded_at, date(2026, 7, 4));
    assert_eq!(
        taken_back.record.retracts(),
        Some(event.address().to_string().as_str()),
        "the retraction names what it takes back, or the two are not one story"
    );

    // Both are on the read path, which is what makes any of it durable.
    let seen = read_back(store, &subject, &event.id).await;
    assert_eq!(seen.status, FactStatus::Archived);
    assert_eq!(
        seen.content, event.content,
        "the words are untouched: it is marked, not edited"
    );
    let account = read_back(store, &subject, &taken_back.record.id).await;
    assert_eq!(account, taken_back.record);
}

/// **A retraction with no reason still records the act, and says the
/// reason is missing rather than inventing one.**
///
/// The reason is optional and a row still has to carry content, so the
/// absent case writes a sentence either way. The risk it leaves behind is that the sentence is jojobot's
/// and not a caller's: it must state only what happened and that nobody
/// said why, because a plausible-sounding reason here would be
/// indistinguishable later from one somebody actually gave.
pub async fn a_retraction_needs_no_reason<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-unreasoned");
    let event = capture(
        store,
        NewFact::about(subject.clone(), "it happened", date(2026, 7, 3)),
    )
    .await;

    let taken_back = store
        .retract(
            &event.address(),
            None,
            date(2026, 7, 4),
            &other_caller(),
            None,
        )
        .await
        .expect("a retraction without a reason is still a retraction");

    // The act landed in full: the row is marked and the account is a real
    // record, linked, dated, and on the read path like any other.
    assert_eq!(taken_back.retracted.status, FactStatus::Archived);
    assert_eq!(
        taken_back.record.retracts(),
        Some(event.address().to_string().as_str()),
    );
    assert_eq!(
        read_back(store, &subject, &taken_back.record.id).await,
        taken_back.record,
    );

    // And the content says the reason is absent — it does not stand in for
    // one. Asserted as the two things a later reader needs to be able to
    // tell apart, rather than as an exact string nobody may reword.
    let content = taken_back.record.content.to_lowercase();
    assert!(
        content.contains("retracted"),
        "the record has to say what happened: {content:?}"
    );
    assert!(
        content.contains("no reason"),
        "…and that nobody gave a reason, rather than supplying one: {content:?}"
    );
}

/// **One-way, and the three ways of asking for the reverse are all
/// refused.** Retracting twice, retracting the retraction, and editing the
/// status back are the same wish wearing three faces — so no single one of
/// them is the whole test.
pub async fn a_retraction_is_one_way<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-oneway");
    let event = capture(
        store,
        NewFact::about(subject.clone(), "it happened", date(2026, 7, 3)),
    )
    .await;
    let taken_back = store
        .retract(
            &event.address(),
            Some("it did not, in fact"),
            date(2026, 7, 4),
            &other_caller(),
            None,
        )
        .await
        .expect("the first retraction lands");

    let again = store
        .retract(
            &event.address(),
            Some("again"),
            date(2026, 7, 5),
            &other_caller(),
            None,
        )
        .await;
    // **Refused as already-done, never as impossible.** The caller asked
    // for a state jojobot is holding: an answer that says the retraction
    // did not happen and cannot happen is false about the record and about
    // what to do next.
    assert!(
        matches!(again, Err(MemoryError::AlreadyRetracted { .. })),
        "a second retraction is refused because it is already so: {again:?}"
    );

    let the_record = store
        .retract(
            &taken_back.record.address(),
            Some("undo"),
            date(2026, 7, 5),
            &other_caller(),
            None,
        )
        .await;
    assert!(
        matches!(the_record, Err(MemoryError::NotRetractable { .. })),
        "a retraction is not itself retractable: {the_record:?}"
    );

    // The edit path is the third face, and the one a caller reaches for
    // without meaning anything by it.
    let edited = store
        .update_fact(
            &event.address(),
            FactPatch {
                status: Some(FactStatus::Active),
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    assert!(
        matches!(edited, Err(MemoryError::NotRetractable { .. })),
        "a retracted row is not editable back to active: {edited:?}"
    );
    assert_eq!(
        read_back(store, &subject, &event.id).await.status,
        FactStatus::Archived,
        "and none of the three moved it"
    );
}

/// **The marker is machinery, and machinery is not one of the thing's
/// properties.**
///
/// A retraction account is an active record, so its writes fold like any
/// other's — and the key it carries is the one no caller may write. Folded
/// into the dense row it reads as the thing's own property: an agent is
/// told that what this thing IS is a fact address, the operator's page
/// renders it under what the thing is, and the index takes a posting for
/// it.
///
/// The record keeps it. That is where the marker means something, and
/// [`Fact::is_retraction`] is read off it.
pub async fn the_retraction_marker_is_not_one_of_the_things_fields<M: Memory>(store: &M) {
    let subject = EntityId("thing:contract-marker-not-a-field".into());
    let claim = capture(
        store,
        state(NewFact {
            fields: [("cost".to_string(), "40".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "bought at the counter", date(2026, 4, 18))
        }),
    )
    .await;
    assert_eq!(
        thing_fields(store, &subject).await.get("cost"),
        Some(&"40".to_string()),
        "the setup has to have landed, or what is asserted below passes on nothing"
    );

    let taken_back = store
        .retract(
            &claim.address(),
            Some("the receipt said otherwise"),
            date(2026, 4, 19),
            &other_caller(),
            None,
        )
        .await
        .expect("retracting the claim should succeed");

    let held = thing_fields(store, &subject).await;
    assert!(
        !held.contains_key(RETRACTS),
        "the key jojobot writes to mark a record taken back is not a property of the \
         thing: {held:?}"
    );
    assert!(
        !held.contains_key("cost"),
        "…and the retracted claim's own key went with it: {held:?}"
    );

    // The other half: it did not leave the record, which is the only place
    // it ever meant anything.
    let account = read_back(store, &subject, &taken_back.record.id).await;
    assert_eq!(
        account.retracts(),
        Some(claim.address().to_string().as_str()),
        "the account still names what it took back"
    );
    assert!(
        account.is_retraction(),
        "…and still reads as a retraction: {account:?}"
    );
}

/// **Taking the marker off is refused the way writing it is.**
///
/// The set path screens the reserved key so the marker cannot be forged.
/// The clear path is the same key on the same rail: an edit that removes it
/// makes [`Fact::is_retraction`] answer false, which lets the account be
/// retracted — the reversal the one-way rule exists to forbid — and takes
/// away the only machine-readable link from the marked row to its account.
///
/// **The refusal is one move, not a lockout.** The account is an ordinary
/// record otherwise, and the repairs any record gets still reach it.
pub async fn clearing_the_retraction_marker_is_refused<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-clear-marker");
    let event = capture(
        store,
        NewFact::about(subject.clone(), "it happened", date(2026, 7, 3)),
    )
    .await;
    let taken_back = store
        .retract(
            &event.address(),
            Some("it did not, in fact"),
            date(2026, 7, 4),
            &other_caller(),
            None,
        )
        .await
        .expect("the retraction lands");
    let account = taken_back.record.address();

    let refused = store
        .update_fact(
            &account,
            FactPatch {
                clear_fields: vec![RETRACTS.to_string()],
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    assert!(
        matches!(refused, Err(MemoryError::InvalidFact(_))),
        "clearing the reserved key must be refused as hard as writing it: {refused:?}"
    );

    // **The refusal is served verbatim, so it teaches whatever it says** —
    // the same pin the set path carries, because both are text an agent
    // reads and acts on. Read once and asserted on both halves at once: the
    // key it stopped, which is what says this refusal and not some other
    // error came back, and the way out, without which a caller holding a
    // retraction it regrets has nowhere to go but a second attempt at the
    // move that was just refused.
    let said = refused.expect_err("refused above").to_string();
    assert!(
        said.contains(RETRACTS),
        "the refusal names the key it stopped, or the caller cannot tell which \
         refusal this is: {said}"
    );
    assert!(
        said.contains("capture what is so now as a new record"),
        "…and it hands back the move that IS allowed — a new record saying what is \
         so — because the one it refused is the only one a caller would try next: {said}"
    );

    // And nothing moved: the account is still a retraction, so the row it
    // took back is still linked to it and it is still not retractable.
    let still = read_back(store, &subject, &taken_back.record.id).await;
    assert_eq!(
        still.retracts(),
        Some(event.address().to_string().as_str()),
        "the refused edit wrote nothing"
    );
    let reversal = store
        .retract(
            &account,
            Some("undo"),
            date(2026, 7, 5),
            &other_caller(),
            None,
        )
        .await;
    assert!(
        matches!(reversal, Err(MemoryError::NotRetractable { .. })),
        "a retraction of a retraction stays refused: {reversal:?}"
    );

    // The floor rule's other half: the screen refuses the one move, not the
    // record. An ordinary key on the account is set and cleared as usual.
    edit(
        store,
        &account,
        FactPatch {
            fields: [("filed_by".to_string(), "the desk".to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        },
    )
    .await;
    let repaired = edit(
        store,
        &account,
        FactPatch {
            clear_fields: vec!["filed_by".to_string()],
            ..Default::default()
        },
    )
    .await;
    assert!(
        !repaired.fields.contains_key("filed_by"),
        "an ordinary key on a retraction account is still the caller's to clear: {repaired:?}"
    );
    assert!(
        repaired.is_retraction(),
        "…and the repair left the marker where it was: {repaired:?}"
    );
}

/// An address naming nothing is the same miss an edit's is — never a new
/// record, and never a silent success.
pub async fn retracting_an_unknown_address_never_writes<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-retract-miss");
    ensure(store, &subject).await;
    let missed = FactAddress::new(subject.clone(), FactId("f404".into()));

    let refused = store
        .retract(
            &missed,
            Some("nothing here"),
            date(2026, 7, 4),
            &other_caller(),
            None,
        )
        .await;
    assert!(
        matches!(refused, Err(MemoryError::UnknownFact { .. })),
        "a missed address is a miss, not a create: {refused:?}"
    );
    assert!(
        !store
            .recall(&subject)
            .await
            .expect("recall should succeed")
            .iter()
            .any(|f| f.id == missed.local),
        "nothing was written at the address that missed"
    );
}

// --- the write guard, on the write path ----------------------------------

/// TEMPORARY(9.3.5) kept witness: W: Stored/Supplied existence matrix.
/// 🚨 **An exact handle collision is refused and stays refused — no token
/// clears it — and a near-miss is caught and its own override lifts it —
/// asked of a stored row and a record the build supplies, in one call**
/// (rule 234).
///
/// **Both stores are arguments, not a choice of two functions.** A caller
/// cannot supply the stored half alone: the supplied half is not a second
/// entry point somebody has to remember to also call, so it cannot be
/// silently dropped from a suite that calls this one — a gap no assertion
/// can catch on its own, because a call nobody made leaves nothing to
/// fail. Two same-named people can never merge into one portrait silently
/// (rule 61) is the stored answer; the collision refusing a shipped name
/// even harder is the supplied one. Written once against a
/// [`support::Backing`], never twice by hand — two hand-written copies of
/// this already existed and had already drifted: the stored one checked a
/// candidate's reason and its source, the supplied one checked neither.
pub async fn add_entity_guards_hold_for_stored_and_supplied<M: Memory, S: Memory>(
    stored: &M,
    supplied: &S,
) {
    add_entity_guards_hold_for(
        stored,
        &support::Stored {
            handle: EntityId::person("person:contract-alpha"),
            name: "Alpha",
            source: "crm-card",
        },
    )
    .await;
    add_entity_guards_hold_for(supplied, &support::Supplied).await;
}

async fn add_entity_guards_hold_for<M: Memory, B: support::Backing<M>>(store: &M, backing: &B) {
    let (existing, source) = backing.existing(store).await;
    let kind = existing.kind().expect("an existing handle names a kind");

    // ── exact collision: refused, and no token clears it ──────────────
    let outcome = store
        .add_entity(NewEntity::new(
            existing.clone(),
            "Somebody Else's Name",
            "user-named",
        ))
        .await
        .expect("the call itself succeeds; the guard answers in the result");
    let Guarded::Blocked {
        attempted,
        candidates,
    } = outcome
    else {
        panic!("an exact handle collision must be refused: {existing}");
    };
    assert_eq!(
        candidates[0].reason,
        guard::MatchReason::ExactHandle,
        "the candidate's reason must name an exact match: {candidates:?}",
    );
    assert_eq!(
        candidates[0].source, source,
        "the candidate must report the existing thing's own source: {candidates:?}",
    );
    let token = guard::override_token(&attempted, &candidates);
    let forced = store
        .add_entity(NewEntity {
            override_token: Some(token),
            ..NewEntity::new(existing.clone(), "Somebody Else's Name", "user-named")
        })
        .await
        .expect("the call itself succeeds; the guard answers in the result");
    assert!(
        matches!(forced, Guarded::Blocked { .. }),
        "an exact handle collision is never overridable: {forced:?}",
    );
    // **The read every existing thing answers, stored or supplied** — a
    // whole-entity lookup like [`read_entity`]'s is `list_entities`-backed,
    // and `list_entities` is deliberately narrower than the existence gate
    // (`Provisioned`'s to widen, not this contract's to test), so it cannot
    // stand in for both backings here.
    assert!(
        store.fields(&existing).await.is_ok(),
        "the existing thing must still resolve after a refused write: {existing}",
    );

    // ── near miss: caught, and its own override lifts it ──────────────
    let slug = existing.slug();
    let near = EntityId::new(kind, &slug[..slug.len() - 1]);
    let outcome = store
        .add_entity(NewEntity::new(near.clone(), "Near Miss", "user-named"))
        .await
        .expect("the call itself succeeds; the guard answers in the result");
    let Guarded::Blocked {
        attempted,
        candidates,
    } = outcome
    else {
        panic!("a one-edit-off handle must be reported: {near}");
    };
    assert!(
        candidates.iter().any(|m| m.handle == existing),
        "the existing thing itself must be the candidate: {candidates:?}",
    );
    assert!(
        store
            .list_entities(Some(kind))
            .await
            .expect("list_entities should succeed")
            .iter()
            .all(|e| e.id != near),
        "a blocked add must write nothing",
    );
    assert!(
        matches!(
            store
                .add_entity(NewEntity {
                    override_token: Some("0000000000000000".into()),
                    ..NewEntity::new(near.clone(), "Near Miss", "user-named")
                })
                .await
                .expect("the call itself succeeds; the guard answers in the result"),
            Guarded::Blocked { .. }
        ),
        "a token nobody minted lifts nothing",
    );
    let token = guard::override_token(&attempted, &candidates);
    let lifted = add(
        store,
        NewEntity {
            override_token: Some(token),
            // Asked for only where the refusal rests on the name alone.
            override_reason: candidates
                .iter()
                .any(|m| m.reason.needs_a_reason())
                .then(|| "a genuinely different thing".to_string()),
            ..NewEntity::new(near.clone(), "Near Miss", "user-named")
        },
    )
    .await;
    assert_eq!(
        lifted.id, near,
        "the refusal's own token must let a genuinely different thing through",
    );
}

/// 🚨 **A LISTING answers for a stored thing and a supplied one alike —
/// asked of both in one call** (rule 234): naming a kind, or naming none,
/// has to return everything the store holds of it AND everything the
/// build supplies — a listing that answered only for rows would make a
/// shipped view invisible to the one verb whose whole job is saying what
/// is there.
///
/// **Both stores are arguments, not a choice of two functions** — see
/// [`add_entity_guards_hold_for_stored_and_supplied`], the same shape for
/// the same reason: the supplied half cannot be silently dropped from a
/// suite that calls this one. `list_entities` resolving what the build
/// supplies is a supplied-resolving decorator's job, not the bare store's,
/// so the caller passes a bare store for the stored half and one that
/// resolves supplied records for the other — each asked the question it
/// can actually answer.
pub async fn an_existing_thing_appears_in_its_kinds_listing_stored_and_supplied<
    M: Memory,
    S: Memory,
>(
    stored: &M,
    supplied: &S,
) {
    an_existing_thing_is_in_its_kinds_listing(
        stored,
        &support::Stored {
            handle: EntityId("thing:contract-listed-thing".into()),
            name: "Listed",
            source: "user-named",
        },
    )
    .await;
    an_existing_thing_is_in_its_kinds_listing(supplied, &support::Supplied).await;
}
async fn an_existing_thing_is_in_its_kinds_listing<M: Memory, B: support::Backing<M>>(
    store: &M,
    backing: &B,
) {
    let (existing, _source) = backing.existing(store).await;
    let kind = existing.kind().expect("an existing handle names a kind");
    assert!(
        store
            .list_entities(Some(kind))
            .await
            .expect("list_entities should succeed")
            .iter()
            .any(|e| e.id == existing),
        "the existing thing must appear in its kind's listing: {existing}",
    );
    assert!(
        store
            .list_entities(None)
            .await
            .expect("list_entities should succeed")
            .iter()
            .any(|e| e.id == existing),
        "the existing thing must appear in the unfiltered listing: {existing}",
    );
    // **The negative half of the same read**: a kind nothing here answers
    // to selects nothing, stored or supplied — a listing that returned
    // everything regardless of the filter would pass the assertions above
    // for the wrong reason.
    let other = if kind == EntityKind::THING {
        EntityKind::PERSON
    } else {
        EntityKind::THING
    };
    assert!(
        store
            .list_entities(Some(other))
            .await
            .expect("list_entities should succeed")
            .iter()
            .all(|e| e.id != existing),
        "the existing thing appeared under a kind it does not answer to: {existing}",
    );
}

/// Capture's subject must already exist. Not "must not look like
/// something else" — must *be* something: letting a novel subject
/// self-provision a nameless entity would turn every typo or
/// plausible-looking AI handle into a permanent record nobody chose.
/// There is no override on this path either: a genuinely new
/// entity is `add_entity`, then the capture — two deliberate steps.
pub async fn capture_requires_an_existing_subject<M: Memory>(store: &M) {
    let known = EntityId::person("person:contract-zenith");
    add(store, NewEntity::new(known.clone(), "Zenith", "user-named")).await;

    // A fact about an entity that exists: waved straight through, always —
    // otherwise every second fact about someone would need confirming.
    capture(
        store,
        NewFact::about(known.clone(), "likes long walks", date(2026, 7, 1)),
    )
    .await;

    // A near miss comes back with the candidate that explains it…
    let typo = EntityId::person("person:contract-zenit");
    let outcome = store
        .capture(NewFact::about(
            typo.clone(),
            "should not land",
            date(2026, 7, 1),
        ))
        .await
        .expect("the call itself succeeds; the guard answers in the result");
    let Guarded::Blocked { candidates, .. } = outcome else {
        panic!("a near-miss subject must be reported, never provisioned");
    };
    assert!(
        candidates.iter().any(|m| m.handle == known),
        "got {candidates:?}"
    );

    // …and a handle nothing resembles blocks just the same, with nothing
    // to suggest.
    let stranger = EntityId("work:contract-first-mix".into());
    let outcome = store
        .capture(NewFact::about(
            stranger.clone(),
            "32 tracks",
            date(2026, 7, 1),
        ))
        .await
        .expect("the call itself succeeds; the guard answers in the result");
    let Guarded::Blocked {
        attempted,
        candidates,
    } = outcome
    else {
        panic!("an unknown subject must block even with no near match");
    };
    assert_eq!(attempted, stranger, "the guard names the handle it stopped");
    assert!(
        candidates.is_empty(),
        "nothing resembles it: {candidates:?}"
    );

    for blocked in [&typo, &stranger] {
        assert_nothing_recorded(store, blocked).await;
        // …and no entity either. Checking only for facts left the guard's
        // "write NOTHING" half-tested: an adapter that provisioned the doc
        // before screening would still show an empty fact table here.
        assert!(
            store
                .list_entities(None)
                .await
                .expect("list")
                .iter()
                .all(|e| &e.id != blocked),
            "a blocked capture must not have provisioned the entity either ({blocked})"
        );
    }

    // The way through is to mean it: add the entity, then capture.
    add(
        store,
        NewEntity::new(stranger.clone(), "First Mix", "user-named"),
    )
    .await;
    let landed = capture(
        store,
        NewFact::about(stranger.clone(), "32 tracks", date(2026, 7, 1)),
    )
    .await;
    assert_eq!(landed.subject, stranger);
    assert_eq!(
        read_back(store, &stranger, &landed.id).await.content,
        "32 tracks"
    );
    assert_eq!(
        read_entity(store, &stranger).await.source,
        "user-named",
        "existence is sourced by whoever asked for it, never by a side effect"
    );
}

/// The same gate on an **edge's object**: a handle nothing resembles is
/// refused rather than quietly becoming a new node. This is where ask-across
/// rots silently — the edge points at something nobody else references, the
/// walk comes back empty, and nothing looks wrong.
pub async fn capture_requires_an_existing_edge_object<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-edge-stranger");
    add(
        store,
        NewEntity::new(subject.clone(), "Edge Stranger", "user-named"),
    )
    .await;

    let stranger = EntityId("event:contract-unheard-of-fest".into());
    let outcome = store
        .capture(NewFact {
            edge: Some(Edge::new(EdgeShape::Attendance, stranger.clone())),
            ..NewFact::about(subject.clone(), "should not land", date(2026, 7, 1))
        })
        .await
        .expect("the call itself succeeds; the guard answers in the result");
    let Guarded::Blocked {
        attempted,
        candidates,
    } = outcome
    else {
        panic!("an unknown edge object must block even with no near match");
    };
    assert_eq!(attempted, stranger);
    assert!(
        candidates.is_empty(),
        "nothing resembles it: {candidates:?}"
    );
    assert_nothing_recorded(store, &subject).await;
    assert!(
        store
            .list_entities(None)
            .await
            .expect("list")
            .iter()
            .all(|e| e.id != stranger),
        "…and must not have provisioned the object either"
    );

    add(
        store,
        NewEntity::new(stranger.clone(), "Unheard-of Fest", "user-named"),
    )
    .await;
    let landed = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::Attendance, stranger.clone())),
            ..NewFact::about(subject.clone(), "went both nights", date(2026, 7, 1))
        },
    )
    .await;
    assert_eq!(landed.edge.map(|e| e.object), Some(stranger));
}

/// The same gate on an **edge attached later**. A path carrying the code
/// and no spec is one where deleting the check leaves the whole suite
/// green, and the hole is exactly the interesting one: an edge realized
/// after the fact is the day-to-day way edges get drawn.
pub async fn update_fact_requires_an_existing_edge_object<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-late-edge");
    let captured = capture(
        store,
        NewFact::about(subject.clone(), "was somewhere that week", date(2026, 7, 1)),
    )
    .await;

    let stranger = EntityId("place:contract-nowhere-in-particular".into());
    let outcome = store
        .update_fact(
            &captured.address(),
            FactPatch {
                edge: Some(Edge::new(EdgeShape::Location, stranger.clone())),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("the call itself succeeds; the guard answers in the result");
    let Guarded::Blocked {
        attempted,
        candidates,
    } = outcome
    else {
        panic!("an edge object that names no entity must block the edit");
    };
    assert_eq!(attempted, stranger, "the guard names the handle it stopped");
    assert!(
        candidates.is_empty(),
        "nothing resembles it: {candidates:?}"
    );

    assert_eq!(
        read_back(store, &subject, &captured.id).await.edge,
        None,
        "a blocked edit must leave the fact exactly as it was"
    );
    assert!(
        store
            .list_entities(None)
            .await
            .expect("list")
            .iter()
            .all(|e| e.id != stranger),
        "…and must not have provisioned the object either"
    );

    // Two deliberate steps, here as everywhere: add the entity, then write.
    add(
        store,
        NewEntity::new(stranger.clone(), "Nowhere In Particular", "user-named"),
    )
    .await;
    let landed = edit(
        store,
        &captured.address(),
        FactPatch {
            edge: Some(Edge::new(EdgeShape::Location, stranger.clone())),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(landed.edge.map(|e| e.object), Some(stranger));
}

/// 🚨 **The handle-hijack case, decision log 268.** An edge is written at a
/// handle; that handle is renamed away; a NEW entity is created at the
/// vacated handle. Before this slice, an edge's object was stored as the
/// plain handle it was drawn with, so it silently re-resolved to the
/// newcomer the moment one existed — a pointer written at one thing
/// serving a claim about a different one, with no error and no warning.
/// Storing the badge instead removes the handle from the row entirely:
/// there is nothing left in it for a newcomer to inherit.
pub async fn a_rename_and_a_recreated_handle_does_not_hijack_an_edge<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-hijack-subject");
    let original = EntityId("thing:contract-hijack-target".into());
    ensure(store, &subject).await;
    add(
        store,
        NewEntity::new(original.clone(), "The Original", "the roster"),
    )
    .await;

    let fact = capture(
        store,
        NewFact {
            edge: Some(Edge::new(EdgeShape::About, original.clone())),
            ..NewFact::about(
                subject.clone(),
                "drew an edge at the original",
                date(2026, 4, 20),
            )
        },
    )
    .await;

    let renamed_to = EntityId("thing:contract-hijack-elsewhere".into());
    store
        .rename_entity(
            &original,
            &renamed_to,
            None,
            date(2026, 4, 21),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("rename should succeed")
        .written()
        .expect("nothing collides with it");

    // A DIFFERENT entity now claims the vacated handle.
    add(
        store,
        NewEntity::new(original.clone(), "The Newcomer", "the roster"),
    )
    .await;

    let after = store
        .recall(&subject)
        .await
        .expect("the store answers")
        .into_iter()
        .find(|f| f.id == fact.id)
        .expect("the claim is there");
    assert_eq!(
        after.edge.as_ref().map(|e| &e.object),
        Some(&renamed_to),
        "the edge followed the rename to {renamed_to}, or the newcomer hijacked it: {after:?}",
    );
}

/// 🚨 **The same hijack case, on a record's refs.** All three of the
/// permanent-id columns hold an id rather than a name; proving it for
/// `edge.object` and leaving `refs` to rest on "the same mechanism"
/// would leave one of the three proven by argument while the other two
/// are proven by a run.
pub async fn a_rename_and_a_recreated_handle_does_not_hijack_a_ref<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-ref-vacancy-onlooker");
    let original = EntityId("thing:contract-ref-vacancy".into());
    ensure(store, &subject).await;
    add(
        store,
        NewEntity::new(original.clone(), "Krusty", "the roster"),
    )
    .await;

    let fact = capture(
        store,
        NewFact {
            refs: vec![original.clone()],
            ..NewFact::about(
                subject.clone(),
                "pointed a ref at the original",
                date(2026, 4, 20),
            )
        },
    )
    .await;

    let renamed_to = EntityId("thing:contract-ref-departed".into());
    store
        .rename_entity(
            &original,
            &renamed_to,
            None,
            date(2026, 4, 21),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("rename should succeed")
        .written()
        .expect("nothing collides with it");

    // A DIFFERENT entity now claims the vacated handle.
    add(
        store,
        NewEntity::new(original.clone(), "Skinner", "the roster"),
    )
    .await;

    let after = store
        .recall(&subject)
        .await
        .expect("the store answers")
        .into_iter()
        .find(|f| f.id == fact.id)
        .expect("the claim is there");
    assert_eq!(
        after.refs,
        vec![renamed_to.clone()],
        "the ref followed the rename to {renamed_to}, or the newcomer hijacked it: {after:?}",
    );
}

/// 🚨 **The same hijack case, on `entity.parent`.** A child is parented on
/// a handle; that handle is renamed away; a NEW entity is created at the
/// vacated handle. `entity.parent` is stored as the badge the parent
/// wears (rule 268), so the child keeps naming the renamed thing rather
/// than silently adopting the newcomer.
pub async fn a_rename_and_a_recreated_handle_does_not_hijack_a_parent<M: Memory>(store: &M) {
    let original = EntityId("thing:contract-parented-vacancy".into());
    add(
        store,
        NewEntity::new(original.clone(), "Quimby", "the roster"),
    )
    .await;
    let child = EntityId("thing:contract-parented-dependent".into());
    add(
        store,
        NewEntity {
            parent: Some(original.clone()),
            ..NewEntity::new(child.clone(), "Nelson", "the roster")
        },
    )
    .await;

    let renamed_to = EntityId("thing:contract-parented-departed".into());
    store
        .rename_entity(
            &original,
            &renamed_to,
            None,
            date(2026, 4, 21),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("rename should succeed")
        .written()
        .expect("nothing collides with it");

    // A DIFFERENT entity now claims the vacated handle.
    add(
        store,
        NewEntity::new(original.clone(), "Wiggum", "the roster"),
    )
    .await;

    let held = store
        .list_entities(None)
        .await
        .expect("the store answers")
        .into_iter()
        .find(|e| e.id == child)
        .expect("the child is there");
    assert_eq!(
        held.parent.as_ref(),
        Some(&renamed_to),
        "the parent followed the rename to {renamed_to}, or the newcomer hijacked it: {held:?}",
    );
}

/// **A same-handle rename reparents when the parent actually differs.** The
/// handle is not moving, but that is not "nothing changing" once the parent
/// does — `to` naming the same handle as `from` is how a caller reparents
/// without also picking a new slug, since a reslug and a reparent are
/// independent axes of this one verb.
pub async fn a_same_handle_rename_with_a_different_parent_reparents<M: Memory>(store: &M) {
    let old_home = EntityId("thing:contract-reparent-warehouse".into());
    let new_home = EntityId("thing:contract-reparent-workshop".into());
    let child = EntityId("thing:contract-reparent-crate".into());
    add(
        store,
        NewEntity::new(old_home.clone(), "Warehouse", "the roster"),
    )
    .await;
    add(
        store,
        NewEntity::new(new_home.clone(), "Workshop", "the roster"),
    )
    .await;
    add(
        store,
        NewEntity {
            parent: Some(old_home.clone()),
            ..NewEntity::new(child.clone(), "Crate", "the roster")
        },
    )
    .await;

    let renamed = store
        .rename_entity(
            &child,
            &child,
            Some(new_home.clone()),
            date(2026, 6, 1),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("a same-handle call naming a different parent is a reparent")
        .written()
        .expect("a genuine reparent must not be screened as a collision with itself");
    assert_eq!(renamed.id, child, "the handle itself must not move");
    assert_eq!(renamed.parent.as_ref(), Some(&new_home));

    let seen = read_entity(store, &child).await;
    assert_eq!(
        seen.parent.as_ref(),
        Some(&new_home),
        "the move reads back the way it was written: {seen:?}",
    );
}

/// **The paired negative.** Naming the same handle with no parent at all, or
/// the parent the thing already has, asks for nothing to happen — refused
/// exactly as a same-handle call always was, before this verb learned to
/// reparent.
pub async fn a_same_handle_rename_naming_no_real_change_is_still_refused<M: Memory>(store: &M) {
    let home = EntityId("thing:contract-reparent-cellar".into());
    let child = EntityId("thing:contract-reparent-satchel".into());
    add(store, NewEntity::new(home.clone(), "Cellar", "the roster")).await;
    add(
        store,
        NewEntity {
            parent: Some(home.clone()),
            ..NewEntity::new(child.clone(), "Satchel", "the roster")
        },
    )
    .await;

    let no_parent_named = store
        .rename_entity(
            &child,
            &child,
            None,
            date(2026, 6, 1),
            crate::memory::Override::none(),
            None,
        )
        .await;
    assert!(
        matches!(no_parent_named, Err(MemoryError::NothingToRename { .. })),
        "naming the same handle with no parent changes nothing: {no_parent_named:?}",
    );

    let same_parent_named = store
        .rename_entity(
            &child,
            &child,
            Some(home.clone()),
            date(2026, 6, 1),
            crate::memory::Override::none(),
            None,
        )
        .await;
    assert!(
        matches!(same_parent_named, Err(MemoryError::NothingToRename { .. })),
        "naming the parent it already has changes nothing: {same_parent_named:?}",
    );
}

/// **An unknown parent is blocked with candidates, never read as
/// "unchanged."** A same-handle call naming a parent that does not exist is
/// asking for something real, and the near-miss guard is what answers it —
/// not the no-op refusal the two tests above rest on.
pub async fn a_same_handle_rename_naming_an_unknown_parent_is_blocked<M: Memory>(store: &M) {
    let child = EntityId("thing:contract-reparent-hamper".into());
    add(store, NewEntity::new(child.clone(), "Hamper", "the roster")).await;

    let unknown_parent = EntityId("thing:contract-reparent-phantom".into());
    let result = store
        .rename_entity(
            &child,
            &child,
            Some(unknown_parent.clone()),
            date(2026, 6, 1),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("a blocked write is an answer, not a protocol failure");
    match result {
        Guarded::Blocked { attempted, .. } => {
            assert_eq!(
                attempted, unknown_parent,
                "the refusal names what it could not find",
            );
        }
        Guarded::Written(_) => panic!("an unknown parent must not be treated as unchanged"),
    }
}

/// **An entity keeps the other names it answers to**, through the store and
/// back. A nickname that survives only in the caller's request is a nickname
/// the next session has never heard of.
pub async fn add_entity_keeps_its_alternate_names<M: Memory>(store: &M) {
    let id = EntityId::person("person:contract-many-named");
    let added = add(
        store,
        NewEntity {
            aliases: vec!["Contract Nickname".into(), "C.M.N.".into()],
            ..NewEntity::new(id.clone(), "Contract Many-Named", "user-named")
        },
    )
    .await;
    assert_eq!(added.aliases, vec!["Contract Nickname", "C.M.N."]);
    assert_eq!(
        read_entity(store, &id).await,
        added,
        "…on the read path too"
    );

    // The set is replaced whole, and an omitted field is left alone.
    let renamed = store
        .update_entity(
            &id,
            EntityPatch {
                source: Some("crm-card".into()),
                ..Default::default()
            },
        )
        .await
        .expect("update ok")
        .written()
        .expect("not blocked");
    assert_eq!(
        renamed.aliases, added.aliases,
        "an omitted alias set is untouched"
    );

    let replaced = store
        .update_entity(
            &id,
            EntityPatch {
                aliases: Some(vec!["Only This One".into()]),
                ..Default::default()
            },
        )
        .await
        .expect("update ok")
        .written()
        .expect("not blocked");
    assert_eq!(replaced.aliases, vec!["Only This One"]);
    assert_eq!(
        read_entity(store, &id).await.aliases,
        vec!["Only This One"],
        "the replacement is what the store holds, not an addendum beside it"
    );

    // And an alias carrying the separator is refused before anything moves.
    let err = store
        .update_entity(
            &id,
            EntityPatch {
                aliases: Some(vec!["one, two".into()]),
                ..Default::default()
            },
        )
        .await
        .expect_err("an alias with a comma in it must be refused");
    assert!(matches!(err, MemoryError::InvalidEntity(_)), "got {err:?}");
    assert_eq!(read_entity(store, &id).await.aliases, vec!["Only This One"]);
}

/// **The guard knows every name an entity answers to.** Someone filed under
/// one name and called another is one entity; a write arriving under the
/// nickname has to hit the same gate a write under the display name does, or
/// a second record gets created under the name the user actually says and
/// the facts split evenly between the two.
pub async fn add_entity_screens_every_name_an_entity_answers_to<M: Memory>(store: &M) {
    let known = EntityId::person("person:contract-many-labelled");
    add(
        store,
        NewEntity {
            aliases: vec!["Contract Nickname Only".into()],
            ..NewEntity::new(known.clone(), "Contract Many-Labelled", "user-named")
        },
    )
    .await;

    let under_the_alias = EntityId::person("person:contract-nickname-only");
    let outcome = store
        .add_entity(NewEntity::new(
            under_the_alias.clone(),
            "Contract Nickname Only",
            "user-named",
        ))
        .await
        .expect("the call itself succeeds; the guard answers in the result");
    let Guarded::Blocked { candidates, .. } = outcome else {
        panic!("a write under a name the entity already answers to must block");
    };
    assert!(
        candidates.iter().any(|m| m.handle == known),
        "the guard must name the entity that wears it: {candidates:?}"
    );
    assert!(
        store
            .list_entities(None)
            .await
            .expect("list")
            .iter()
            .all(|e| e.id != under_the_alias),
        "a blocked add writes nothing"
    );
}

/// **The handle a caller must supply a record at**, before running either
/// spec below — `known()` is what the creation guard screens against, and a
/// fixture that wired no supplied record there would pass on an index
/// nothing could ever miss (rule 234). The handle is the real shipped
/// view's, on the fictional roster already — the same one the review's
/// own example named.
pub const SUPPLIED_VIEW_FOR_THE_GUARD_SPECS: &str = "view:loops";

/// 🚨 **A stored row at a handle the build supplies as a whole record is named,
/// and left exactly as it is.** The boot logs each one and serves on, so an
/// upgrade never stops the server over a view the operator declared before the
/// build shipped one of that name (rule 508).
///
/// **Paired in the same read**: a supplied handle with no row under it is not
/// named, or a function that named every supplied record would pass. And after
/// the check the stored row is what `add` wrote: finding the collision must not
/// touch the row.
pub async fn a_stored_row_at_a_supplied_handle_is_named_and_left_alone<M: Memory>(store: &M) {
    let real = EntityId("thing:contract-provision-collision".into());
    let alone = EntityId("thing:contract-provision-alone".into());
    add(
        store,
        NewEntity::new(real.clone(), "Really Stored", "contract-fixture"),
    )
    .await;

    let shipped = |id: &EntityId, name: &str| {
        crate::memory::owned::Provision::record(
            Entity {
                folded_names: Vec::new(),
                id: id.clone(),
                kind: EntityKind::THING,
                name: name.into(),
                aliases: Vec::new(),
                source: "jojobot".into(),
                crm: None,
                parent: None,
                boot: Boot::default(),
                merged_into: None,
                badge: None,
                archived: None,
            },
            std::collections::BTreeMap::new(),
        )
    };
    let supplied = crate::memory::owned::Provisions::new(vec![
        shipped(&real, "Shipped Over A Row"),
        shipped(&alone, "Shipped Alone"),
    ]);

    let named = crate::memory::owned::stored_rows_under_supplied_handles(store, &supplied)
        .await
        .expect("finding the stored rows under a supplied handle is not a refusal");
    assert_eq!(
        named,
        vec![real.clone()],
        "the stored row at a supplied handle is named, and the supplied handle with no row is not"
    );

    let still_there = store
        .list_entities(None)
        .await
        .expect("list_entities should succeed")
        .into_iter()
        .find(|e| e.id == real)
        .expect("the real row must survive the check that found the collision");
    assert_eq!(
        still_there.name, "Really Stored",
        "the check must not have touched the real row: {still_there:?}",
    );
}

/// 🚨 **A claim written on a record the build supplies reads back.**
///
/// The write path already lets one land: the existence gate reads what the
/// build supplies, so `capture` on a supplied handle succeeds and hands
/// back an address. **The read path gated on the ROWS alone**, and a store
/// holding no row for that handle answered every read as if the claim did
/// not exist — so a caller was told the write landed and could then reach
/// it by no route at all.
///
/// ⛔️ **An empty answer is not the repair.** The rows are really there;
/// saying nobody ever wrote them turns a loud wrong answer into a quiet
/// one. **The gate reads rows plus what the build supplies, a stored row
/// winning** — the same set the write path already asks (rule 234).
///
/// **Every read that faulted, in one case**, because they fault for one
/// reason and a case covering one of them says nothing about the rest.
pub async fn a_claim_on_a_supplied_record_reads_back<M: Memory>(store: &M) {
    let shipped = EntityId(SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into());
    let written = store
        .capture(state(NewFact {
            fields: [("asks".to_string(), "overdue".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                shipped.clone(),
                "the operator narrowed this one",
                date(2026, 4, 18),
            )
        }))
        .await
        .expect("a claim on a supplied record is a write the gate allows")
        .written()
        .expect("nothing blocks it");

    let recalled = store.recall(&shipped).await.expect("recall answers");
    assert!(
        recalled.iter().any(|f| f.id == written.id),
        "the claim that was just written is not in the read: {recalled:?}",
    );
    assert_eq!(
        store
            .fields(&shipped)
            .await
            .expect("the keys read")
            .get("asks"),
        Some(&"overdue".to_string()),
        "the key the write put on it is not in what the thing holds",
    );
    assert_eq!(
        store
            .history(&shipped, "asks")
            .await
            .expect("the writes behind the key read")
            .len(),
        1,
        "the write behind the key is unreachable",
    );
    assert_eq!(
        store
            .claim_history(&written.address())
            .await
            .expect("the claim's own chain reads")
            .len(),
        1,
        "the claim's chain is unreachable",
    );
    assert!(
        store
            .claim_histories(&shipped)
            .await
            .expect("the chains read")
            .contains_key(&written.id),
        "the claim is missing from the chains of the thing it is filed on",
    );

    // **And a handle nobody has is still a miss**, which is what the gate
    // is for: widening it must not turn every typo into an empty page.
    assert!(
        matches!(
            store
                .recall(&EntityId("view:contract-no-such-view".into()))
                .await,
            Err(MemoryError::UnknownEntity { .. }),
        ),
        "a handle nobody has stopped being a miss",
    );
}

/// 🚨 **A claim written about a record the build supplies is in that record's
/// search document, and the record is ONE document.**
///
/// The store keeps the claim under the handle and holds no entity row to make a
/// document of, so the layer that supplies the record has to carry the claim
/// into the document it builds. **A document with no facts never puts the
/// claim's words in the index**, and a caller who wrote the claim searches for
/// it and is told nothing is there.
///
/// **Asked of `scan_entity` (the path a write refreshes by) and of `scan` (the
/// path a boot builds the index by)**, because each builds the document by its
/// own route. **And paired with a stored thing**, or the case holds on a build
/// that put every claim in every document.
///
/// ⚠️ **Takes the layer that resolves supplied records**, not the bare store:
/// the bare store makes no document for a record it holds no row for.
pub async fn a_claim_on_a_supplied_record_is_in_its_one_document<M: Memory>(served: &M) {
    let shipped = EntityId(SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into());
    let person = EntityId("person:kyle".into());
    add(
        served,
        NewEntity::new(person.clone(), "Kyle", "contract-fixture"),
    )
    .await;
    let about_shipped = capture(
        served,
        state(NewFact::about(
            shipped.clone(),
            "read at dawn, a zarbleflux habit",
            date(2026, 6, 2),
        )),
    )
    .await;
    let about_person = capture(
        served,
        state(NewFact::about(
            person.clone(),
            "keeps a quuxwort jar",
            date(2026, 6, 2),
        )),
    )
    .await;

    let whole = served.scan().await.expect("the scan reads");
    for (handle, claim, other) in [
        (&shipped, &about_shipped, &about_person),
        (&person, &about_person, &about_shipped),
    ] {
        let by_scan: Vec<_> = whole
            .iter()
            .filter(|d| d.entity.as_ref().is_some_and(|e| &e.id == handle))
            .collect();
        assert_eq!(
            by_scan.len(),
            1,
            "{handle} is not exactly one document in the scan: {:?}",
            by_scan.iter().map(|d| &d.doc_id).collect::<Vec<_>>(),
        );
        let by_entity = served
            .scan_entity(handle)
            .await
            .expect("the one-document read answers")
            .unwrap_or_else(|| panic!("{handle} has no document by scan_entity"));
        assert_eq!(
            by_entity.doc_id, by_scan[0].doc_id,
            "the two routes name {handle}'s document differently",
        );
        for (route, doc) in [("scan", by_scan[0]), ("scan_entity", &by_entity)] {
            assert!(
                doc.facts.iter().any(|f| f.address() == claim.address()),
                "{handle}'s document by {route} does not carry its own claim: {:?}",
                doc.facts,
            );
            assert!(
                !doc.facts.iter().any(|f| f.address() == other.address()),
                "{handle}'s document by {route} carries a claim about something else",
            );
        }
    }
}

/// 🚨 **Every entity read either answers for a record the build supplies,
/// or says here why it must not.**
///
/// Which set a read consults is a per-method decision and nothing counts
/// the methods. A read added after the rule was written inherits whichever
/// half its author copied, and no case asks. **This is the count**: one
/// place naming every read on the port, so a new one is a line somebody has
/// to write rather than a behaviour nobody notices.
///
/// **Three groups, and which group a read is in is the content of the
/// case.**
///
/// * **Gated on what EXISTS** — the rows plus what the build supplies (rule
///   234). `recall`, `fields`, `history`, `claim_history`,
///   `claim_histories` and `backing`. These answer for a supplied record,
///   and a handle nobody has is still a miss.
/// * **Rows only, deliberately.** `list_entities` is the base the layer
///   above extends, so a store resolving supplied records here would
///   resolve them twice; `children` derives from it and inherits that.
///   **`scan_entity` does not** — `Provisioned::scan_entity` answers for a
///   supplied record through its own fallback (`supplied_scan`),
///   independent of `list_entities`'s own injection. What either answers
///   for a supplied record is the layer above's claim and is asked where
///   that layer is wired.
/// * **Not a lookup at all.** `built_on` and `referring_to` select claims
///   by a pointer rather than resolving a handle, so a handle nobody has
///   selects nothing. **An empty answer is right here and a miss would be
///   the fault.**
///
/// ⛔️ **The miss half is what carries this case.** Asking only that the
/// reads answer passes on a build where every read answers everything,
/// which is exactly what a read with no gate of its own does.
pub async fn every_entity_read_answers_for_a_supplied_record<M: Memory>(store: &M) {
    let shipped = EntityId(SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into());
    let nobodys = EntityId("view:contract-no-such-view".into());
    let written = store
        .capture(state(NewFact {
            fields: [("holds".to_string(), "the operator's own".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                shipped.clone(),
                "the operator wrote on the record the build ships",
                date(2026, 5, 11),
            )
        }))
        .await
        .expect("a claim on a supplied record is a write the gate allows")
        .written()
        .expect("nothing blocks it");

    // **`backing` is the read this case was written for.** It says which
    // claim stands behind each key, and the port derives it from `fields`
    // and `history` — so a store that overrides it owes the gate they keep,
    // and one that answers without asking tells a caller the handle is fine
    // while every read beside it says it is not.
    let backed = store.backing(&shipped).await.expect("the backing reads");
    assert!(
        backed.contains_key("holds"),
        "the key written on a supplied record has no claim behind it: {backed:?}",
    );

    // ── a handle nobody has is still a miss, on every gated read ────────
    //
    // ⚠️ **Named one at a time on purpose.** Each read carries its own
    // gate, so they fault independently: a case asking this of one of them
    // reports the others as covered and measures nothing about them.
    assert!(
        matches!(
            store.recall(&nobodys).await,
            Err(MemoryError::UnknownEntity { .. })
        ),
        "recall stopped missing a handle nobody has",
    );
    assert!(
        matches!(
            store.fields(&nobodys).await,
            Err(MemoryError::UnknownEntity { .. })
        ),
        "fields stopped missing a handle nobody has",
    );
    assert!(
        matches!(
            store.history(&nobodys, "holds").await,
            Err(MemoryError::UnknownEntity { .. })
        ),
        "history stopped missing a handle nobody has",
    );
    assert!(
        matches!(
            store
                .claim_history(&FactAddress::new(nobodys.clone(), written.id.clone()))
                .await,
            Err(MemoryError::UnknownEntity { .. })
        ),
        "claim_history stopped missing a handle nobody has",
    );
    assert!(
        matches!(
            store.claim_histories(&nobodys).await,
            Err(MemoryError::UnknownEntity { .. })
        ),
        "claim_histories stopped missing a handle nobody has",
    );
    assert!(
        matches!(
            store.backing(&nobodys).await,
            Err(MemoryError::UnknownEntity { .. })
        ),
        "backing answers for a handle nobody has, while every read beside it misses",
    );

    // ── the two reads that are a selection rather than a lookup ────────
    //
    // **Each is asked twice in one read**, because an emptiness on its own
    // holds identically on a build where the read returns nothing at all.
    // The positive is that the selection reaches a supplied record; the
    // negative is that a handle nobody has selects nothing rather than
    // missing.
    let pointer = EntityId("person:contract-supplied-pointer".into());
    add(
        store,
        NewEntity::new(pointer.clone(), "Contract Pointer", "contract-fixture"),
    )
    .await;
    let points_at_it = capture(
        store,
        state(NewFact {
            fields: [("asks".to_string(), shipped.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(pointer.clone(), "runs the shipped one", date(2026, 5, 12))
        }),
    )
    .await;
    let stands_on_it = capture(
        store,
        NewFact {
            derived_from: Some(written.address()),
            ..NewFact::about(
                pointer.clone(),
                "so the shipped one is narrowed",
                date(2026, 5, 13),
            )
        },
    )
    .await;

    let standing_on = store
        .built_on(&written.address())
        .await
        .expect("the lineage of a claim on a supplied record reads");
    assert!(
        standing_on.iter().any(|f| f.id == stands_on_it.id),
        "a claim built on one written on a supplied record is unreachable from it",
    );
    assert!(
        store
            .built_on(&FactAddress::new(nobodys.clone(), written.id.clone()))
            .await
            .expect("a lineage read is a selection on a pointer, never a lookup")
            .is_empty(),
        "a lineage read of a handle nobody has selected something",
    );

    let pointing = store
        .referring_to(&shipped)
        .await
        .expect("what points at a supplied record reads");
    assert!(
        pointing.iter().any(|f| f.id == points_at_it.id),
        "a key holding a supplied record's handle does not answer from the far end",
    );
    assert!(
        store
            .referring_to(&nobodys)
            .await
            .expect("a pointer read is a selection, never a lookup")
            .is_empty(),
        "a pointer read of a handle nobody has selected something",
    );
}

/// **Every existence-gated read answers alike for a stored record and a
/// supplied one — the pairing [`every_entity_read_answers_for_a_supplied_record`]
/// does not carry.** That one proves the supplied side and the miss side,
/// never that the two answer alike; this closes the gap the same way
/// [`an_existing_thing_appears_in_its_kinds_listing_stored_and_supplied`]
/// already does for `list_entities` — one assertion body, run once against
/// each backing, through [`support::Backing`].
///
/// **Not a rewrite of [`a_claim_on_a_supplied_record_reads_back`]**, which
/// stays the wider single-store proof; this is the doubled contract's own
/// case, so the parity question cannot drift from the supplied one the same
/// way the listing question already had.
pub async fn a_captured_claim_reads_through_every_gated_read_stored_and_supplied<
    M: Memory,
    S: Memory,
>(
    stored: &M,
    supplied: &S,
) {
    a_captured_claim_reads_through_every_gated_read(
        stored,
        &support::Stored {
            handle: EntityId("thing:contract-gated-read-stored".into()),
            name: "Gated Read Stored",
            source: "user-named",
        },
    )
    .await;
    a_captured_claim_reads_through_every_gated_read(supplied, &support::Supplied).await;
}

/// One backing's half of
/// [`a_captured_claim_reads_through_every_gated_read_stored_and_supplied`]:
/// capture a claim, then read it back through every existence-gated read
/// this port has — `recall`, `fields`, `history`, `claim_history`,
/// `claim_histories` and `backing` — asserting each answers with exactly
/// what was just written.
async fn a_captured_claim_reads_through_every_gated_read<M: Memory, B: support::Backing<M>>(
    store: &M,
    backing: &B,
) {
    let (existing, _source) = backing.existing(store).await;
    // **`store.capture` directly, never the `ensure`-then-capture helper.**
    // `ensure` provisions through `list_entities`, which is rows-only by
    // design (rule 234) — a supplied backing exists nowhere else, so
    // `ensure` would read it as absent and collide with it on `add_entity`.
    // The write path's own existence gate already reads the rows plus what
    // the build supplies, so the plain capture is what a caller really
    // sends against either backing.
    let written = store
        .capture(state(NewFact {
            fields: [("contract-gate-probe".to_string(), "held".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                existing.clone(),
                "the operator wrote on it",
                date(2026, 5, 21),
            )
        }))
        .await
        .expect("a claim on either backing is a write the gate allows")
        .written()
        .expect("nothing blocks it");

    let recalled = store.recall(&existing).await.expect("recall answers");
    assert!(
        recalled.iter().any(|f| f.id == written.id),
        "recall does not answer alike for this backing: {recalled:?}",
    );
    assert_eq!(
        store
            .fields(&existing)
            .await
            .expect("the keys read")
            .get("contract-gate-probe"),
        Some(&"held".to_string()),
        "fields does not answer alike for this backing",
    );
    assert_eq!(
        store
            .history(&existing, "contract-gate-probe")
            .await
            .expect("the writes behind the key read")
            .len(),
        1,
        "history does not answer alike for this backing",
    );
    assert_eq!(
        store
            .claim_history(&written.address())
            .await
            .expect("the claim's own chain reads")
            .len(),
        1,
        "claim_history does not answer alike for this backing",
    );
    assert!(
        store
            .claim_histories(&existing)
            .await
            .expect("the chains read")
            .contains_key(&written.id),
        "claim_histories does not answer alike for this backing",
    );
    let backed = store.backing(&existing).await.expect("the backing reads");
    assert!(
        backed.contains_key("contract-gate-probe"),
        "backing does not answer alike for this backing: {backed:?}",
    );
}

/// TEMPORARY(9.3.4) kept witness: W: Stored/Supplied edit.
/// **Editing a claim filed on a supplied record's subject lands, exactly as
/// it does on a stored one.**
///
/// `update_fact` addresses by `FactAddress` and never re-touches the record
/// the claim is filed on except to resolve `address.home` — which it does
/// through the same rows-plus-supplied set every other gated read asks (rule
/// 234). The claim row itself is a real row regardless of what its subject
/// is, so no special case is needed here and none is missing; this pins
/// that so a later refactor cannot quietly narrow the resolution `update_fact`
/// shares with the reads above.
///
/// **Both halves, run once each**, the same way the reads above do: a store
/// that refused every edit on a handle it did not itself create would pass
/// the supplied half alone identically to one that resolves it correctly.
pub async fn an_edit_on_a_captured_claim_lands_stored_and_supplied<M: Memory, S: Memory>(
    stored: &M,
    supplied: &S,
) {
    an_edit_on_a_captured_claim_lands(
        stored,
        &support::Stored {
            handle: EntityId("thing:contract-edit-lands-stored".into()),
            name: "Edit Lands Stored",
            source: "user-named",
        },
    )
    .await;
    an_edit_on_a_captured_claim_lands(supplied, &support::Supplied).await;
}

async fn an_edit_on_a_captured_claim_lands<M: Memory, B: support::Backing<M>>(
    store: &M,
    backing: &B,
) {
    let (existing, _source) = backing.existing(store).await;
    let written = store
        .capture(NewFact::about(
            existing.clone(),
            "before the edit",
            date(2026, 5, 22),
        ))
        .await
        .expect("a claim on either backing is a write the gate allows")
        .written()
        .expect("nothing blocks it");

    let edited = store
        .update_fact(
            &written.address(),
            FactPatch {
                content: Some("after the edit".to_string()),
                provenance: Some(Provenance::Inference),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("an edit on either backing's claim is a write the gate allows")
        .written()
        .unwrap_or_else(|| panic!("nothing should block editing the claim on {existing}"));
    assert_eq!(
        edited.content, "after the edit",
        "the edit did not land on the claim's own record",
    );

    let recalled = store.recall(&existing).await.expect("recall answers");
    assert!(
        recalled
            .iter()
            .any(|f| f.id == written.id && f.content == "after the edit"),
        "the edit is not visible through the ordinary read: {recalled:?}",
    );
}

/// TEMPORARY(9.3.4) kept witness: W: Stored/Supplied retract.
/// **Retracting a claim filed on a supplied record's subject lands, exactly
/// as it does on a stored one.**
///
/// `retract` addresses by `FactAddress` and resolves `address.home` through
/// the same rows-plus-supplied set every other gated read asks (rule 234),
/// the way [`an_edit_on_a_captured_claim_lands`] pins for `update_fact`. If
/// a store's resolution disagrees between the two verbs, this is where that
/// shows.
///
/// **Both halves, run once each**, the same way the reads above do: a store
/// that refused every retraction on a handle it did not itself create would
/// pass the supplied half alone identically to one that resolves it
/// correctly.
pub async fn a_retraction_on_a_captured_claim_lands_stored_and_supplied<M: Memory, S: Memory>(
    stored: &M,
    supplied: &S,
) {
    a_retraction_on_a_captured_claim_lands(
        stored,
        &support::Stored {
            handle: EntityId("thing:contract-retract-lands-stored".into()),
            name: "Retract Lands Stored",
            source: "user-named",
        },
    )
    .await;
    a_retraction_on_a_captured_claim_lands(supplied, &support::Supplied).await;
}

async fn a_retraction_on_a_captured_claim_lands<M: Memory, B: support::Backing<M>>(
    store: &M,
    backing: &B,
) {
    let (existing, _source) = backing.existing(store).await;
    let written = store
        .capture(NewFact::about(
            existing.clone(),
            "before the retraction",
            date(2026, 5, 22),
        ))
        .await
        .expect("a claim on either backing is a write the gate allows")
        .written()
        .expect("nothing blocks it");

    let taken_back = store
        .retract(
            &written.address(),
            Some("no longer true"),
            date(2026, 5, 23),
            &other_caller(),
            None,
        )
        .await
        .expect("a retraction on either backing's claim is a write the gate allows");
    assert_eq!(
        taken_back.retracted.status,
        FactStatus::Archived,
        "the claim on {existing} was not marked retracted",
    );

    let recalled = store.recall(&existing).await.expect("recall answers");
    assert!(
        recalled
            .iter()
            .any(|f| f.id == written.id && f.status == FactStatus::Archived),
        "the retraction is not visible through the ordinary read: {recalled:?}",
    );
}

/// **Renaming a record the build supplies is refused, never a silent
/// no-op — and never a claim that it moved to itself.**
/// `rename_entity`'s existence check reads stored rows only,
/// deliberately excluding what the build supplies — a comment beside it
/// names why: resolving that check through `known()` would let a
/// supplied handle pass it and fall through every guard below, while
/// the mutation itself only ever touches stored rows. Nothing would
/// move, and the caller would still be told `Guarded::Written`.
///
/// **Paired with a stored rename that still works**, or a store that
/// refuses every rename outright would pass this case identically to
/// the one it exists to catch.
pub async fn a_rename_of_a_supplied_handle_is_refused_not_a_silent_no_op<M: Memory>(store: &M) {
    let shipped = EntityId(SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into());
    let target = EntityId("view:contract-supplied-rename-target".into());

    let err = store
        .rename_entity(
            &shipped,
            &target,
            None,
            date(2026, 6, 10),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect_err("a rename of a build-supplied handle must be refused, not silently accepted");
    assert!(
        matches!(&err, MemoryError::SuppliedHandle { attempted } if attempted == &shipped.to_string()),
        "a supplied handle's rename must say it is a supplied record with no row to move, \
         never a bare miss, and never a claim that it moved to itself: {err:?}",
    );
    assert!(
        store
            .list_entities(None)
            .await
            .expect("list_entities should succeed")
            .iter()
            .all(|e| e.id != target),
        "the destination handle must not exist: a refused rename wrote nothing",
    );

    // A genuinely stored thing still renames — the case this one must
    // be told apart from is a store that refuses every rename outright.
    let was = EntityId("thing:contract-supplied-rename-stored".into());
    add(
        store,
        NewEntity::new(was.clone(), "Stored, Not Supplied", "contract-fixture"),
    )
    .await;
    let now = EntityId("thing:contract-supplied-rename-stored-now".into());
    store
        .rename_entity(
            &was,
            &now,
            None,
            date(2026, 6, 10),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("a stored entity's rename should succeed")
        .written()
        .expect("nothing collides with the destination");
    assert!(
        store
            .list_entities(None)
            .await
            .expect("list_entities should succeed")
            .iter()
            .any(|e| e.id == now),
        "a genuinely stored rename must land",
    );
}

/// **An entity's history returns every earlier value, in order, each naming the
/// session that made it.** A display name, an alias set, a page, an archive and a
/// restore each leave a version, and the version before it is not touched. The
/// current read at the end answers as it always did.
///
/// **The pair of every assertion is the one beside it**: a store that kept only
/// the latest row would pass the last version and fail the first, and one that
/// kept the order wrongly would fail the sequence of sessions.
pub async fn an_entity_history_returns_each_earlier_value_in_order_naming_its_session<M: Memory>(
    store: &M,
) {
    let marge = EntityId("person:teddy".into());
    store
        .add_entity(NewEntity {
            session: Some("s001".into()),
            ..NewEntity::new(marge.clone(), "Teddy", "contract-fixture")
        })
        .await
        .expect("add_entity should succeed")
        .written()
        .expect("nothing collides");
    store
        .update_entity(
            &marge,
            EntityPatch {
                name: Some("Theodore".into()),
                session: Some("s002".into()),
                ..EntityPatch::default()
            },
        )
        .await
        .expect("a rename of the display name")
        .written()
        .expect("nothing collides");
    store
        .update_entity(
            &marge,
            EntityPatch {
                aliases: Some(vec!["Ted".into()]),
                session: Some("s003".into()),
                ..EntityPatch::default()
            },
        )
        .await
        .expect("an alias change")
        .written()
        .expect("nothing collides");
    store
        .set_prose(&marge, "Keeps the blue hair tidy.", Some("s004"))
        .await
        .expect("a prose write");
    store
        .archive_entity(&marge, "entered twice", Some("s005"))
        .await
        .expect("an archive");
    store
        .restore_entity(&marge, None, Some("s006"))
        .await
        .expect("a restore");

    let versions = store
        .entity_history(&marge)
        .await
        .expect("entity_history should succeed");

    let held = |at: usize| {
        versions[at]
            .snapshot
            .clone()
            .unwrap_or_else(|| panic!("version {} kept no row", at + 1))
    };
    assert_eq!(versions.len(), 6, "one version per write: {versions:?}");
    assert_eq!(
        versions.iter().map(|v| v.ordinal).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5, 6],
        "counted from one, in the order they happened"
    );
    assert_eq!(
        versions
            .iter()
            .map(|v| v.session.clone().unwrap_or_default())
            .collect::<Vec<_>>(),
        vec!["s001", "s002", "s003", "s004", "s005", "s006"],
        "each version names the session that made it"
    );
    assert!(
        versions.iter().all(|v| v.written_at.is_some()),
        "each version says when it happened"
    );
    assert_eq!(
        versions
            .iter()
            .enumerate()
            .map(|(at, _)| held(at).name)
            .collect::<Vec<_>>(),
        vec![
            "Teddy", "Theodore", "Theodore", "Theodore", "Theodore", "Theodore"
        ],
        "the name each version held; the first one is not overwritten"
    );
    assert_eq!(held(1).aliases, Vec::<String>::new());
    assert_eq!(held(2).aliases, vec!["Ted".to_string()]);
    assert_eq!(held(2).prose, "");
    assert_eq!(held(3).prose, "Keeps the blue hair tidy.");
    assert_eq!(held(3).archived_reason, None);
    assert_eq!(held(4).archived_reason.as_deref(), Some("entered twice"));
    assert!(held(4).archived_at.is_some());
    assert_eq!(
        held(5).archived_reason,
        None,
        "a restore leaves a version with no archive state"
    );

    // The projection answers as it always did.
    let current = store
        .list_entities(None)
        .await
        .expect("a current read")
        .into_iter()
        .find(|entity| entity.id == marge)
        .expect("the entity is there");
    assert_eq!(current.name, "Theodore");
    assert_eq!(current.aliases, vec!["Ted".to_string()]);
    assert!(current.archived.is_none());

    // A handle that names nothing is a miss, not an empty history.
    assert!(matches!(
        store
            .entity_history(&EntityId("person:contract-never-made".into()))
            .await,
        Err(MemoryError::UnknownEntity { .. })
    ));
}

/// **A merge is in the history of the thing it folded and of the children it
/// moved.** The survivor's history holds the versions of every thing folded into
/// it, through the things folded into those, each marked with the handle of the
/// thing that wrote it and in the order they were written. Each child the fold
/// serves under the survivor gains a version naming the survivor and the session
/// that merged. A thing nothing was folded into holds only its own.
///
/// **Paired with the control beside it**: the lone thing is read after the
/// merges, so a history that took every version in the store would fail it.
pub async fn a_merge_is_in_the_history_of_the_survivor_and_of_the_children_it_moved<M: Memory>(
    store: &M,
) {
    let keep = EntityId("topic:contract-hollow".into());
    let dup = EntityId("topic:contract-brook".into());
    let old = EntityId("topic:contract-glen".into());
    let kid = EntityId("topic:contract-sapling".into());
    let lone = EntityId("topic:contract-tarn".into());
    for (id, name, parent, session) in [
        (&keep, "Hollow Barn", None, "run-keep"),
        (&dup, "Brook Mill", None, "run-dup"),
        (&old, "Glen Forge", None, "run-old"),
        (&kid, "Sapling Row", Some(old.clone()), "run-kid"),
        (&lone, "Tarn Hut", None, "run-lone"),
    ] {
        add(
            store,
            NewEntity {
                parent,
                session: Some(session.into()),
                ..NewEntity::new(id.clone(), name, "contract-fixture")
            },
        )
        .await;
    }
    store
        .update_entity(
            &dup,
            EntityPatch {
                name: Some("Brook Mill Two".into()),
                session: Some("run-rename".into()),
                ..EntityPatch::default()
            },
        )
        .await
        .expect("a rename")
        .written()
        .expect("nothing collides");
    for (folded, into, session) in [
        (&old, &dup, "run-first-fold"),
        (&dup, &keep, "run-second-fold"),
    ] {
        store
            .merge(
                folded,
                into,
                Some("one place under two names"),
                date(2026, 8, 3),
                &other_caller(),
                Some(session),
            )
            .await
            .expect("the fold lands");
    }

    let seen = |versions: &[crate::memory::EntityVersion]| -> Vec<(String, Option<String>)> {
        versions
            .iter()
            .map(|v| (v.thing.to_string(), v.session.clone()))
            .collect()
    };
    let expected = |rows: &[(&EntityId, &str)]| -> Vec<(String, Option<String>)> {
        rows.iter()
            .map(|(thing, session)| (thing.to_string(), Some(session.to_string())))
            .collect()
    };

    let survivor = store
        .entity_history(&keep)
        .await
        .expect("the survivor's history");
    assert_eq!(
        seen(&survivor),
        expected(&[
            (&keep, "run-keep"),
            (&dup, "run-dup"),
            (&old, "run-old"),
            (&dup, "run-rename"),
            (&old, "run-first-fold"),
            (&dup, "run-second-fold"),
        ]),
        "the survivor's history is every version of the things folded into it, in the order written: {survivor:?}"
    );
    assert_eq!(
        survivor.iter().map(|v| v.ordinal).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5, 6],
        "counted from one over the whole list"
    );

    let child = store
        .entity_history(&kid)
        .await
        .expect("the child's history");
    assert_eq!(
        seen(&child),
        expected(&[
            (&kid, "run-kid"),
            (&kid, "run-first-fold"),
            (&kid, "run-second-fold"),
        ]),
        "each fold that serves the child under a new parent is a version of the child: {child:?}"
    );
    assert_eq!(
        child
            .iter()
            .map(|v| v.snapshot.as_ref().and_then(|s| s.parent.clone()))
            .collect::<Vec<_>>(),
        vec![Some(old.clone()), Some(dup.clone()), Some(keep.clone())],
        "the parent each version held"
    );

    let alone = store.entity_history(&lone).await.expect("a lone history");
    assert_eq!(
        seen(&alone),
        expected(&[(&lone, "run-lone")]),
        "a thing nothing was folded into holds only its own: {alone:?}"
    );
}

/// **Archiving persists the reason and the moment, and survives a read taken
/// after the write** — the storage half of the caller-facing bar, which
/// proves the same thing behaviourally through the served surface. Both the
/// fake and the real store answer for this, through [`run_all`].
///
/// **Paired with a live entity, untouched by the same write** — the negative
/// alone would pass on a store that answered `archived` for everything.
pub async fn archive_entity_persists_the_reason_and_the_moment<M: Memory>(store: &M) {
    let target = add(
        store,
        NewEntity::new(
            EntityId("person:contract-marked-target".into()),
            "Marked Target",
            "contract-fixture",
        ),
    )
    .await;
    let untouched = add(
        store,
        NewEntity::new(
            EntityId("person:contract-marked-untouched".into()),
            "Marked Untouched",
            "contract-fixture",
        ),
    )
    .await;

    let before = jiff::Timestamp::now();
    let written = store
        .archive_entity(&target.id, "a mistaken write", None)
        .await
        .expect("archive_entity should succeed");
    let after = jiff::Timestamp::now();

    let state = written
        .archived
        .as_ref()
        .expect("archive_entity must set archived on what it returns");
    assert_eq!(state.reason, "a mistaken write", "{state:?}");
    assert!(
        state.at >= before && state.at <= after,
        "the moment must be stamped by the store, between the call's own bounds: {state:?}",
    );

    // Read-back, through the raw port rather than the answer the write
    // handed back — the bar every other write on this port holds to.
    let index = store
        .list_entities(None)
        .await
        .expect("list_entities should succeed");
    let reread = index
        .iter()
        .find(|e| e.id == target.id)
        .expect("the archived entity must still be listed by the raw port");
    assert_eq!(
        reread.archived.as_ref(),
        Some(state),
        "archiving must survive a read taken after the write: {reread:?}",
    );
    let still_live = index
        .iter()
        .find(|e| e.id == untouched.id)
        .expect("the untouched entity must still be listed");
    assert!(
        still_live.archived.is_none(),
        "archiving one entity must not touch another: {still_live:?}",
    );
}

/// **A second archive is refused, never a silent overwrite** — the same
/// one-way rule [`check_retractable`] holds for a claim jojobot is already
/// holding archived.
///
/// **Paired with a fresh archive, which still lands** — the negative alone
/// would pass on a store that refused every archive outright.
pub async fn a_second_archive_is_refused_not_overwritten<M: Memory>(store: &M) {
    let target = add(
        store,
        NewEntity::new(
            EntityId("person:contract-marked-twice".into()),
            "Marked Twice",
            "contract-fixture",
        ),
    )
    .await;
    let first = store
        .archive_entity(&target.id, "a mistaken write", None)
        .await
        .expect("the first archive should succeed")
        .archived
        .expect("the first archive must set archived");

    let err = store
        .archive_entity(&target.id, "somebody not relevant at all", None)
        .await
        .expect_err("a second archive must be refused, not silently accepted");
    assert!(
        matches!(&err, MemoryError::AlreadyArchived { attempted } if attempted == &target.id.to_string()),
        "a second archive must say the entity is already archived: {err:?}",
    );

    let index = store
        .list_entities(None)
        .await
        .expect("list_entities should succeed");
    let reread = index
        .iter()
        .find(|e| e.id == target.id)
        .expect("the entity must still be listed");
    assert_eq!(
        reread.archived.as_ref(),
        Some(&first),
        "a refused second archive must leave the first reason and moment untouched: {reread:?}",
    );
}

/// **Naming a build-supplied record has no row to mark, and the refusal says
/// so rather than reading as a bare miss** — the same shape
/// `rename_entity`'s own supplied-handle refusal takes.
///
/// **Paired with a genuinely stored entity, which still archives** — a store
/// that refused every archive outright would pass the negative alone.
pub async fn an_archive_of_a_supplied_handle_is_refused_not_a_silent_no_op<M: Memory>(store: &M) {
    let shipped = EntityId(SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into());
    let err = store
        .archive_entity(&shipped, "a mistaken write", None)
        .await
        .expect_err("archiving a build-supplied handle must be refused, not silently accepted");
    assert!(
        matches!(&err, MemoryError::SuppliedHandle { attempted } if attempted == &shipped.to_string()),
        "a supplied handle's archive must say it is a supplied record with no row to mark, never \
         a bare miss: {err:?}",
    );

    let stored = add(
        store,
        NewEntity::new(
            EntityId("person:contract-marked-supplied-stored".into()),
            "Marked Supplied Stored",
            "contract-fixture",
        ),
    )
    .await;
    let written = store
        .archive_entity(&stored.id, "a mistaken write", None)
        .await
        .expect("a genuinely stored entity's archive should succeed");
    assert!(
        written.archived.is_some(),
        "a genuinely stored archive must land",
    );
}

/// **Naming a build-supplied record on either side of a fold is refused,
/// never a bare miss** — `merge`'s existence check reads stored rows only,
/// deliberately excluding what the build supplies, exactly as
/// `rename_entity`'s does; a supplied record's handle reads, lists and
/// searches as existing, so `UnknownEntity` there would be a lie the caller
/// has no way to catch.
///
/// **Paired with a genuinely unknown handle, which still misses as such** —
/// or a store that answered `SuppliedHandle` for every not-found handle
/// would pass this case identically to the one it exists to catch (rule
/// 234).
pub async fn a_merge_naming_a_supplied_handle_is_refused_not_a_silent_no_op<M: Memory>(store: &M) {
    let shipped = EntityId(SUPPLIED_VIEW_FOR_THE_GUARD_SPECS.into());
    let stored = EntityId("thing:contract-supplied-merge-stored".into());
    add(
        store,
        NewEntity::new(
            stored.clone(),
            "Merge Stored, Not Supplied",
            "contract-fixture",
        ),
    )
    .await;

    // The supplied record as the duplicate side.
    let as_folded = store
        .merge(
            &shipped,
            &stored,
            None,
            date(2026, 6, 13),
            &other_caller(),
            None,
        )
        .await
        .expect_err("folding a build-supplied record away must be refused");
    assert!(
        matches!(&as_folded, MemoryError::SuppliedHandle { attempted } if attempted == &shipped.to_string()),
        "a supplied record named as the duplicate must say it is a supplied record with no \
         row to move, never a bare miss: {as_folded:?}",
    );

    // The supplied record as the survivor side.
    let as_survivor = store
        .merge(
            &stored,
            &shipped,
            None,
            date(2026, 6, 13),
            &other_caller(),
            None,
        )
        .await
        .expect_err("folding a stored record into a build-supplied one must be refused");
    assert!(
        matches!(&as_survivor, MemoryError::SuppliedHandle { attempted } if attempted == &shipped.to_string()),
        "a supplied record named as the survivor must say the same: {as_survivor:?}",
    );

    assert!(
        store
            .list_entities(None)
            .await
            .expect("list_entities should succeed")
            .iter()
            .all(|e| e.id != stored || e.merged_into.is_none()),
        "a refused fold must write nothing: the stored side must not end up folded away",
    );

    // A genuinely unknown handle still misses as such — the case this one
    // must be told apart from is a store that answers SuppliedHandle for
    // every miss.
    let nobody = EntityId("thing:contract-supplied-merge-nobody".into());
    let unknown = store
        .merge(
            &nobody,
            &stored,
            None,
            date(2026, 6, 13),
            &other_caller(),
            None,
        )
        .await
        .expect_err("a handle nothing ever held must still miss");
    assert!(
        matches!(&unknown, MemoryError::UnknownEntity { attempted, .. } if attempted == &nobody.to_string()),
        "a genuinely unknown handle must miss as such, not as a supplied one: {unknown:?}",
    );
}

/// **A genuine move still says where the thing went; a handle nothing
/// ever held still misses — from `rename_entity` itself**, not only
/// the pure resolver [`super::resolve_handle`] already covers.
///
/// Paired so the two misses cannot be confused: a store that answered
/// `HandleMoved` for every not-found handle would still pass the
/// second half alone, and one that answered `UnknownEntity` for every
/// not-found handle would still pass the first half alone.
pub async fn a_second_rename_of_a_stale_handle_reports_where_it_went<M: Memory>(store: &M) {
    let was = EntityId("thing:contract-double-rename-was".into());
    add(
        store,
        NewEntity::new(was.clone(), "Double Rename", "contract-fixture"),
    )
    .await;
    let now = EntityId("work:contract-double-rename-now".into());
    store
        .rename_entity(
            &was,
            &now,
            None,
            date(2026, 6, 11),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("the first rename lands")
        .written()
        .expect("nothing collides with the destination");

    let elsewhere = EntityId("person:contract-double-rename-elsewhere".into());
    let moved = store
        .rename_entity(
            &was,
            &elsewhere,
            None,
            date(2026, 6, 12),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect_err("a stale handle must not be renamed as if it still had a row");
    assert!(
        matches!(&moved, MemoryError::HandleMoved { attempted, now: reported }
            if attempted == &was.to_string() && reported == &now.to_string()),
        "a genuinely moved handle must say where it went: {moved:?}",
    );

    let never = EntityId("person:contract-rename-attempt-never-existed".into());
    let missed = store
        .rename_entity(
            &never,
            &elsewhere,
            None,
            date(2026, 6, 12),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect_err("a handle nothing ever held must miss");
    assert!(
        matches!(&missed, MemoryError::UnknownEntity { attempted, .. }
            if attempted == &never.to_string()),
        "a handle nothing ever held must be a bare miss, not a move: {missed:?}",
    );
}

/// An entity write with a malformed field is refused outright — a name that
/// could break out of its frontmatter line never reaches the store.
pub async fn malformed_entity_fields_are_rejected<M: Memory>(store: &M) {
    let id = EntityId::person("person:contract-injector");
    for (name, source, crm) in [
        ("", "user-named", None),
        ("ok", "", None),
        ("bad\nid: person:contract-someone-else", "user-named", None),
        ("bad ```", "user-named", None),
        // A cross-link must stay one token on its frontmatter line, so
        // whitespace, a comma and a backtick are all refused whatever the
        // task layer's grammar is.
        ("ok", "user-named", Some("card 874")),
        ("ok", "user-named", Some("ENG-421,ENG-422")),
        ("ok", "user-named", Some("ENG-`421`")),
        ("ok", "user-named", Some("")),
    ] {
        let err = store
            .add_entity(NewEntity {
                crm: crm.map(str::to_string),
                ..NewEntity::new(id.clone(), name, source)
            })
            .await
            .expect_err("a malformed entity field must be rejected");
        assert!(
            matches!(err, MemoryError::InvalidEntity(_)),
            "expected InvalidEntity for {name:?}/{source:?}/{crm:?}, got {err:?}"
        );
    }
}

/// **The cross-link takes the task layer's own grammar.** `crm` points at
/// this entity in whatever system holds the operator's tasks, and that
/// system decides how it addresses things: `card:874` in one, `ENG-421` in
/// another. A validator that accepted only one of those refused the link
/// outright to every other layer, which left the entity with no way to
/// record it at all.
pub async fn a_cross_link_takes_the_task_layers_own_grammar<M: Memory>(store: &M) {
    let id = EntityId::person("person:contract-crosslink");
    add(
        store,
        NewEntity {
            crm: Some("ENG-421".into()),
            ..NewEntity::new(id.clone(), "Beta", "user-named")
        },
    )
    .await;
    let seen = read_entity(store, &id).await;
    assert_eq!(seen.crm.as_deref(), Some("ENG-421"));
}

/// **A frontmatter field at the validator's limit survives the store.**
///
/// `source` and `crm` are screened by one rule — one plain line, at most
/// two hundred characters — and a column narrower than that rule refuses a
/// value the domain admits. The write is already past every check jojobot
/// makes when the store answers, so nothing above the port sees it coming,
/// and a double cannot answer for it: a double keeps whatever bytes it is
/// handed, whatever a column would have said.
///
/// The two fields are written together and asserted apart, because they
/// are two columns and a widening that reaches one leaves the other
/// exactly as it was.
pub async fn a_field_at_the_validators_limit_survives_storage<M: Memory>(store: &M) {
    let id = EntityId::person("person:contract-brimful");
    let source = format!("{:-<200}", "contract-source-");
    let crm = format!("{:0<200}", "card:");
    assert_eq!(
        (source.chars().count(), crm.chars().count()),
        (200, 200),
        "this case is about the limit only if it writes the limit",
    );

    add(
        store,
        NewEntity {
            crm: Some(crm.clone()),
            ..NewEntity::new(id.clone(), "Omicron", source.clone())
        },
    )
    .await;

    let seen = read_entity(store, &id).await;
    assert_eq!(
        seen.source, source,
        "the source the validator admits comes back whole",
    );
    assert_eq!(
        seen.crm.as_deref(),
        Some(crm.as_str()),
        "…and so does the cross-link, which is a column of its own",
    );
}

// --- declared types ------------------------------------------------------

/// Declare a type the store is expected to keep.
async fn declare<M: Memory>(store: &M, declared: DeclaredType) -> DeclaredType {
    let name = declared.name.clone();
    store
        .declare_type(declared, None)
        .await
        .unwrap_or_else(|e| panic!("declaring '{name}' should succeed: {e}"))
}

/// One type out of the store's own listing.
async fn read_type<M: Memory>(store: &M, name: &str) -> DeclaredType {
    store
        .declared_types()
        .await
        .expect("declared_types should succeed")
        .into_iter()
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("declared_types must return '{name}'"))
}

/// **A declared type reads back, complete and in the order it was
/// declared.**
///
/// The order is a claim and not a convenience: an answer names the keys a
/// record holds and lacks in the type's own order, so a store that sorted
/// them by name would replace an order somebody chose with one nobody did.
/// It is asserted with keys whose declared order is NOT their alphabetical
/// order, or a sorting store passes this unchanged.
pub async fn a_declared_type_reads_back<M: Memory>(store: &M) {
    let declared = DeclaredType::new(
        "contract-tenancy",
        vec![
            Field::required("starts", ValueType::Date),
            Field::required("rooms", ValueType::Number),
            Field::required("building", ValueType::Reference),
            Field::required("active", ValueType::Boolean),
        ],
    );
    let written = declare(store, declared.clone()).await;
    assert_eq!(written, declared, "the store returns what it stored");
    assert_eq!(
        read_type(store, "contract-tenancy").await,
        declared,
        "…and a later read returns it unchanged, keys and order and all",
    );

    // The negative the read rests on: nothing invents a type nobody
    // declared. Without it the assertions above hold on a store that
    // answers every question with every type it can think of.
    let known = store
        .declared_types()
        .await
        .expect("declared_types should succeed");
    assert!(
        !known.iter().any(|t| t.name == "contract-never-declared"),
        "a type nobody declared is not in the store: {known:?}",
    );
}

/// **The roster is ordered by type name, never by when each was declared.**
///
/// Declaration order records when somebody happened to write something, and
/// no reader can reason from that — the operator's ruling. Declared out of
/// alphabetical order on purpose, or a store that happens to keep
/// declaration order passes this unchanged.
pub async fn the_type_roster_is_ordered_by_name<M: Memory>(store: &M) {
    let one_key = |name: &str| DeclaredType::new(name, vec![Field::required("k", ValueType::Text)]);
    declare(store, one_key("contract-zebra-roster")).await;
    declare(store, one_key("contract-apple-roster")).await;
    declare(store, one_key("contract-mango-roster")).await;

    let names: Vec<String> = store
        .declared_types()
        .await
        .expect("declared_types should succeed")
        .into_iter()
        .map(|t| t.name)
        .filter(|n| n.ends_with("-roster"))
        .collect();

    assert_eq!(
        names,
        vec![
            "contract-apple-roster".to_string(),
            "contract-mango-roster".to_string(),
            "contract-zebra-roster".to_string(),
        ],
        "the roster reads back sorted by name, however the types were declared: {names:?}",
    );
}

/// **Declaring again replaces the keys whole.**
///
/// A type is the set of keys it names now. One that accumulated every key
/// it had ever named would describe no record at all, and every match
/// against it would report keys the writer had already dropped as lacking.
pub async fn declaring_a_type_again_replaces_its_keys<M: Memory>(store: &M) {
    declare(
        store,
        DeclaredType::new(
            "contract-parcel",
            vec![
                Field::required("weight", ValueType::Number),
                Field::required("sender", ValueType::Reference),
            ],
        ),
    )
    .await;
    let second = DeclaredType::new(
        "contract-parcel",
        vec![
            Field::required("weight", ValueType::Number),
            Field::required("arrives", ValueType::Date),
        ],
    );
    declare(store, second.clone()).await;

    assert_eq!(
        read_type(store, "contract-parcel").await,
        second,
        "the second declaration is what the type is now",
    );
    assert_eq!(
        store
            .declared_types()
            .await
            .expect("declared_types should succeed")
            .iter()
            .filter(|t| t.name == "contract-parcel")
            .count(),
        1,
        "and it replaced the first rather than standing beside it",
    );
}

/// **A type with no keys is refused, and the store keeps nothing.**
///
/// A type arrives complete with its fields. A bare name is a type nobody
/// can query by, and it would have to be configured into usefulness before
/// it did anything.
///
/// Both halves: the refusal, and that the refusal wrote nothing. A store
/// that errored after inserting the name would pass the first alone.
pub async fn a_type_with_no_keys_is_refused_and_writes_nothing<M: Memory>(store: &M) {
    let refused = store
        .declare_type(DeclaredType::new("contract-empty", vec![]), None)
        .await;
    assert!(
        matches!(refused, Err(MemoryError::InvalidType(_))),
        "a type is the keys it names: {refused:?}",
    );
    let known = store
        .declared_types()
        .await
        .expect("declared_types should succeed");
    assert!(
        !known.iter().any(|t| t.name == "contract-empty"),
        "a refused declaration leaves nothing behind: {known:?}",
    );

    // The positive it rests on: the same store takes a declaration that
    // does name a key, so the absence above is the refusal and not a store
    // that declares nothing at all.
    declare(
        store,
        DeclaredType::new(
            "contract-not-empty",
            vec![Field::required("x", ValueType::Text)],
        ),
    )
    .await;
    assert_eq!(read_type(store, "contract-not-empty").await.fields.len(), 1);
}

/// TEMPORARY(9.3.5) kept witness: W: old declaration gates.
/// **A type that ships with the software is closed to callers, and the
/// store is what closes it.**
///
/// Three claims in one case, because each is worthless without the others.
/// The origin survives being written and read back — a store that dropped
/// it would leave every shipped type looking like a caller's. A caller's
/// declaration over that name is refused and changes nothing. And the same
/// caller's own type still replaces on redeclare, so what was refused is
/// the origin and not the act of redeclaring.
pub async fn a_shipped_type_refuses_a_callers_redeclaration<M: Memory>(store: &M) {
    let shipped = DeclaredType::shipped(
        "contract-rota",
        vec![
            Field::required("starts", ValueType::Date),
            Field::required("cover", ValueType::Reference),
        ],
    );
    declare(store, shipped.clone()).await;
    assert_eq!(
        read_type(store, "contract-rota").await.origin,
        Origin::Shipped,
        "where the type came from survives the store",
    );

    let refused = store
        .declare_type(
            DeclaredType::new(
                "contract-rota",
                vec![Field::required("starts", ValueType::Date)],
            ),
            None,
        )
        .await;
    assert!(
        matches!(refused, Err(MemoryError::ShippedType { .. })),
        "a caller cannot declare over a type the software ships: {refused:?}",
    );
    assert_eq!(
        read_type(store, "contract-rota").await,
        shipped,
        "…and the refused declaration left the shipped type exactly as it was",
    );

    // The positive the refusal rests on: redeclaring is not what was
    // refused. Without this the case above passes on a store that refuses
    // every second declaration of any name at all.
    declare(
        store,
        DeclaredType::new(
            "contract-shift",
            vec![Field::required("starts", ValueType::Date)],
        ),
    )
    .await;
    let replaced = DeclaredType::new(
        "contract-shift",
        vec![Field::required("cover", ValueType::Text)],
    );
    declare(store, replaced.clone()).await;
    assert_eq!(
        read_type(store, "contract-shift").await,
        replaced,
        "a caller's own type replaces on redeclare, origin and all",
    );
    assert_eq!(
        read_type(store, "contract-shift").await.origin,
        Origin::Declared,
        "and a caller's type reads back as a caller's",
    );
}

/// **A shipped write landing on a caller's own declaration is not a refusal,
/// and it is not silent either.**
///
/// [`a_shipped_type_refuses_a_callers_redeclaration`] covers the direction
/// `guard_replacement` closes: a caller cannot write over a type the
/// software ships. This is the other direction, which that guard never
/// checked and still does not — the software's own write replaces a
/// caller's declaration on purpose. Redeclaring the name is refused exactly
/// as before; the refusal now also names what was there.
///
/// **Three claims, and the middle one is the point of this case**: the
/// caller's keys are really gone from the type itself, unaffected by any of
/// this; the refusal that follows names them; and a second shipped write —
/// the software's own row replaced a second time, the way a reboot repeats
/// the seed — does not touch, or duplicate, what the first one remembered.
pub async fn a_shipped_write_displacing_a_callers_type_is_remembered<M: Memory>(store: &M) {
    let theirs = DeclaredType::new(
        "contract-roster",
        vec![Field::required("shift_lead", ValueType::Reference)],
    );
    declare(store, theirs.clone()).await;

    let shipped = DeclaredType::shipped(
        "contract-roster",
        vec![Field::required("starts", ValueType::Date)],
    );
    declare(store, shipped.clone()).await;
    assert_eq!(
        read_type(store, "contract-roster").await,
        shipped,
        "the software's write replaced the caller's type, exactly as an ordinary replacement \
         does",
    );

    let redeclare = || {
        store.declare_type(
            DeclaredType::new(
                "contract-roster",
                vec![Field::required("starts", ValueType::Date)],
            ),
            None,
        )
    };
    let Err(MemoryError::ShippedType { displaced, .. }) = redeclare().await else {
        panic!("redeclaring a shipped name is still refused");
    };
    let displaced =
        displaced.unwrap_or_else(|| panic!("the refusal names what the caller's own type held"));
    assert_eq!(
        displaced.fields, theirs.fields,
        "the keys the caller's declaration named, exactly as declared",
    );

    // **The same record, reached by the standalone read too** — not only
    // through the refusal a redeclaration meets. A query that resolves the
    // name (`answers_type`, `fits_type`) has no redeclaration to be refused
    // by, so it reaches this instead.
    assert_eq!(
        store
            .displaced_type("contract-roster")
            .await
            .expect("the read answers"),
        Some(displaced.clone()),
        "the standalone read answers the same record the refusal carries",
    );

    // The pair this rests on: a second shipped write, landing on the
    // software's OWN previous row rather than a caller's — a reboot
    // repeating the seed — must not touch or duplicate what the first
    // write remembered.
    declare(store, shipped.clone()).await;
    let Err(MemoryError::ShippedType {
        displaced: still, ..
    }) = redeclare().await
    else {
        panic!("redeclaring a shipped name is still refused");
    };
    assert_eq!(
        still,
        Some(displaced),
        "a second shipped write, over its own previous row, leaves what the first one \
         remembered exactly as it was",
    );
}

/// **A shipped type declared for the first time displaces nothing** — the
/// positive [`a_shipped_write_displacing_a_callers_type_is_remembered`]
/// rests on. Without it, a store that always reported SOME displacement on
/// a shipped redeclaration would pass that case for the wrong reason, and
/// every ordinary boot — landing on a name that was never a caller's —
/// would cry wolf.
pub async fn a_shipped_type_declared_fresh_displaces_nothing<M: Memory>(store: &M) {
    let shipped = DeclaredType::shipped(
        "contract-fresh-rota",
        vec![Field::required("starts", ValueType::Date)],
    );
    declare(store, shipped).await;

    let refused = store
        .declare_type(
            DeclaredType::new(
                "contract-fresh-rota",
                vec![Field::required("starts", ValueType::Date)],
            ),
            None,
        )
        .await;
    let Err(MemoryError::ShippedType { displaced, .. }) = refused else {
        panic!("redeclaring a shipped name is still refused: {refused:?}");
    };
    assert_eq!(
        displaced, None,
        "nothing was ever a caller's under this name, so the refusal names nothing",
    );
    assert_eq!(
        store
            .displaced_type("contract-fresh-rota")
            .await
            .expect("the read answers"),
        None,
        "…and the standalone read agrees",
    );
}

/// **Two types may name one key and mean their own thing by it — through
/// the store.**
///
/// Keys are scoped by the type that names them and registered nowhere, so
/// there is no list of legal keys anywhere and nothing to keep in step. A
/// store keying its rows on the key name alone would lose one of these, and
/// nothing above it could tell.
pub async fn two_stored_types_may_name_one_key<M: Memory>(store: &M) {
    declare(
        store,
        DeclaredType::new(
            "contract-seating",
            vec![Field::required("seats", ValueType::Text)],
        ),
    )
    .await;
    declare(
        store,
        DeclaredType::new(
            "contract-booking",
            vec![Field::required("seats", ValueType::Number)],
        ),
    )
    .await;

    assert_eq!(
        read_type(store, "contract-seating").await.fields[0].holds,
        ValueType::Text,
    );
    assert_eq!(
        read_type(store, "contract-booking").await.fields[0].holds,
        ValueType::Number,
        "one key name, two types, and each keeps what it declared",
    );
}

/// **A type read back out of the store still matches a record nobody
/// declared.**
///
/// The journey, rather than the function: the declaration goes into the
/// store, comes back out, and matches a loose bag of keys that was never
/// told which type it was. This is what makes matching structural in the
/// built system rather than in one pure function — a store that mangled a
/// key name or a value type would leave the domain's own cases green and
/// every real query wrong.
pub async fn a_stored_type_matches_a_record_that_never_declared_it<M: Memory>(store: &M) {
    declare(
        store,
        DeclaredType::new(
            "contract-shipment",
            vec![
                Field::required("weight", ValueType::Number),
                Field::required("arrives", ValueType::Date),
            ],
        ),
    )
    .await;
    let stored = read_type(store, "contract-shipment").await;

    let loose: std::collections::BTreeMap<String, String> = [("weight", "12")]
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    let found = stored
        .matched_by(&loose)
        .expect("a record carrying one of the keys answers the type");
    assert_eq!(found.held, vec!["weight"]);
    assert_eq!(
        found.lacking,
        vec!["arrives"],
        "a partial match comes back and names what it lacks: {found:?}",
    );

    // And the negative it rests on, with the same stored type: a record
    // sharing no key is not a match, or "it matched" says nothing.
    let unrelated: std::collections::BTreeMap<String, String> =
        [("mood".to_string(), "curious".to_string())]
            .into_iter()
            .collect();
    assert_eq!(stored.matched_by(&unrelated), None);
}

/// Run the whole contract against one store.
/// **A kind selects its objects, and each one's page comes back whole.**
///
/// The journey rather than the function: the prose goes into the store,
/// and a query that named a KIND — never a handle — brings it back. A
/// charter is prose, so this is the shape behind "the objects of a kind,
/// with their prose", and nothing on this path knows what a charter is.
///
/// It asserts containment rather than the whole list: the contract runs
/// every case against one store, so other cases' entities are legitimately
/// there. The negative it rests on is a different kind, which must NOT be
/// in a kind-scoped answer however many objects share the store.
pub async fn a_graph_query_selects_a_kind_and_returns_its_prose<M: Memory>(store: &M) {
    let one = EntityId("bot:contract-graph-one".into());
    let two = EntityId("bot:contract-graph-two".into());
    let outsider = EntityId::person("person:contract-graph-outsider");
    for id in [&one, &two, &outsider] {
        ensure(store, id).await;
    }
    // Several paragraphs, because prose comes back WHOLE and a store that
    // kept the first line would satisfy a one-line fixture.
    let charter = "Keeps the roster.\n\nHard line: never writes to the ledger.\n\nWorks in \
                   the yard.";
    store
        .set_prose(&one, charter, None)
        .await
        .expect("set_prose should succeed");
    store
        .set_prose(&outsider, "Not a bot, and holds a page anyway.", None)
        .await
        .expect("set_prose should succeed");

    let found = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                kind: Some(EntityKind::BOT),
                ..graph::Selection::default()
            },
            include: graph::Include {
                facts: false,
                prose: true,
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
    .expect("a kind is a selection")
    .objects;

    let page = |id: &EntityId| {
        found
            .iter()
            .find(|o| &o.entity.id == id)
            .map(|o| o.prose.clone().unwrap_or_default())
    };
    assert_eq!(
        page(&one).as_deref(),
        Some(charter),
        "the page comes back whole, through a query that named only a kind",
    );
    assert_eq!(
        page(&two).as_deref(),
        Some(""),
        "a bot with no page comes back with an empty one, not missing from the answer",
    );
    assert_eq!(
        page(&outsider),
        None,
        "and the kind filter holds: a person is not in an answer about bots",
    );
}

/// **A key's VALUE selects, over a value that survived storage — and the
/// edge beside it is walkable from either end.**
///
/// Two claims about the store in one case, because they are one write.
/// The value carries the punctuation battery for the reason
/// [`an_event_survives_capture`] does: a markdown store rewrites markdown,
/// so a filter comparing against what the caller SENT will miss what the
/// store KEPT, and a fake that stores bytes verbatim never shows it.
///
/// The negative is the same key with the other value, which must select
/// the other record — a build ignoring the value passes the positive and
/// fails here.
pub async fn a_graph_query_filters_on_a_stored_value_and_walks_an_edge<M: Memory>(store: &M) {
    let gathering = EntityId("event:contract-graph-gathering".into());
    let coming = EntityId::person("person:contract-graph-coming");
    let staying = EntityId::person("person:contract-graph-staying");
    ensure(store, &gathering).await;

    let yes = "yes = certain, ~confirmed~ 100% ünïcode";
    let reply = |who: &EntityId, answer: &str, said: &str| {
        state(NewFact {
            edge: Some(Edge::new(EdgeShape::Attendance, gathering.clone())),
            fields: [("answer".to_string(), answer.to_string())]
                .into_iter()
                .collect(),
            refs: Vec::new(),
            ..NewFact::about(who.clone(), said, date(2026, 8, 10))
        })
    };
    capture(store, reply(&coming, yes, "will be there")).await;
    capture(store, reply(&staying, "no", "cannot make it")).await;

    let selected = |answer: &str| {
        let answer = answer.to_string();
        async move {
            let found = graph::walk(
                &crate::memory::testing::reads_of(store),
                &[],
                &graph::GraphQuery {
                    select: graph::Selection {
                        fields: vec![graph::FieldFilter::holding("answer", &answer)],
                        ..graph::Selection::default()
                    },
                    ..graph::GraphQuery::default()
                },
            )
            .await
            .expect("a key filter is a selection")
            .objects;
            found
                .iter()
                .map(|o| o.entity.id.clone())
                .collect::<Vec<_>>()
        }
    };
    let confirmed = selected(yes).await;
    assert!(
        confirmed.contains(&coming),
        "the value the store KEPT is what the filter must match: {confirmed:?}",
    );
    assert!(
        !confirmed.contains(&staying),
        "and the other answer is not in it: {confirmed:?}",
    );
    let declined = selected("no").await;
    assert!(
        declined.contains(&staying) && !declined.contains(&coming),
        "the same key with the other value selects the other record: {declined:?}",
    );

    // The edge, walked back from the thing both records point at. The
    // guests were never named in this query: they are reached.
    let walked = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(gathering.clone()),
                ..graph::Selection::default()
            },
            include: graph::Include::default(),
            follow: Some(graph::Follow {
                along: graph::Along::Edge(EdgeShape::Attendance),
                direction: Some(graph::Direction::In),
                depth: 1,
                keeping: Vec::new(),
                fits_type: None,
            }),
            history: None,
            masked: Default::default(),
        },
    )
    .await
    .expect("a subject with a walk")
    .objects;
    let reached: Vec<&EntityId> = walked[0].connected.iter().map(|o| &o.entity.id).collect();
    assert!(
        reached.contains(&&coming) && reached.contains(&&staying),
        "both guests hang off the gathering: {reached:?}",
    );
    let brought = walked[0]
        .connected
        .iter()
        .find(|o| o.entity.id == coming)
        .expect("the guest who is coming");
    assert!(
        brought.facts.iter().any(|f| f.content == "will be there"),
        "and a reached object arrives carrying its own records: {brought:?}",
    );
    assert_eq!(
        brought.via,
        Some(graph::Via {
            link: graph::Link::Edge(EdgeShape::Attendance),
            direction: graph::Direction::In,
            retracted: false,
        }),
        "which says how the walk got to it, and that the claim behind it stands",
    );
}

/// 🚨 **A document's id is the entity's badge, not its handle — so it
/// survives a rewrite and is not the name anybody sends.**
///
/// The index evicts a document by its id. While that id WAS the handle, the
/// two were one thing and a rename would have had to move the postings with
/// it. **The badge is what makes them separable**, and this is the read that
/// says the seam is open rather than merely present in a column.
///
/// **Three reads.** A rewrite of the entity leaves the document's id alone;
/// two entities never share one; and the id is not the handle, which is the
/// half that fails on a store where the seam is still collapsed and the
/// other two pass.
pub async fn a_documents_id_is_not_the_handle_and_survives_a_rewrite<M: Memory>(store: &M) {
    let held = EntityId::person("person:contract-stamped");
    let other = EntityId::person("person:contract-inked");
    ensure(store, &held).await;
    ensure(store, &other).await;

    let id_of = |scanned: &[crate::memory::search::DocScan], who: &EntityId| {
        scanned
            .iter()
            .find(|d| d.entity.as_ref().is_some_and(|e| &e.id == who))
            .unwrap_or_else(|| panic!("{who:?} is not in the scan"))
            .doc_id
            .clone()
    };

    let before = store.scan().await.expect("the store scans");
    let badge = id_of(&before, &held);
    assert_ne!(
        badge,
        held.to_string(),
        "the document's id is the handle, so the two cannot come apart and a rename would \
         have to move the postings with it",
    );
    assert_ne!(
        badge,
        id_of(&before, &other),
        "two entities share a document id, so evicting one would evict the other",
    );

    store
        .update_entity(
            &held,
            EntityPatch {
                name: Some("Contract Badged, renamed".into()),
                ..Default::default()
            },
        )
        .await
        .expect("update_entity should succeed")
        .written()
        .expect("the guard waves it through");
    let after = store.scan().await.expect("the store scans");
    assert_eq!(
        id_of(&after, &held),
        badge,
        "the entity was rewritten and its document became a different one, so what the index \
         holds under the old id is now unreachable",
    );
}

/// 🚨 **Is this held as a VALUE anywhere, under a key the caller cannot
/// name — as opposed to sitting in prose.**
///
/// Selecting by a named key exists and reporting one key's values exists.
/// **Neither asks whether a string is a value at all**, and that is what
/// *did somebody record this so it can be asked for later* reduces to: a
/// caller knows what was written and not where it went.
///
/// 🚨 **The prose half is the one that matters.** The same string written
/// into a sentence must NOT match — a claim's wording is not something a
/// later question can be asked of, and an answer that could not tell the
/// two apart would be the breadth verb wearing this one's name.
///
/// **And a string held nowhere comes back empty**, so neither half passes
/// on a store where the selection reaches everything or nothing.
pub async fn a_value_is_found_without_naming_the_key_it_is_under<M: Memory>(store: &M) {
    let filed = EntityId::person("person:contract-filed");
    let spoken = EntityId::person("person:contract-spoken");
    ensure(store, &filed).await;
    ensure(store, &spoken).await;

    let day = "2026-08-11";
    capture(
        store,
        state(NewFact {
            fields: [("serviced_on".to_string(), day.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(filed.clone(), "the service happened", date(2026, 8, 11))
        }),
    )
    .await;
    // The same string, written into the sentence and held under no key.
    capture(
        store,
        NewFact::about(
            spoken.clone(),
            format!("the service happened on {day}").as_str(),
            date(2026, 8, 11),
        ),
    )
    .await;

    let holding = |value: &str| {
        let value = value.to_string();
        async move {
            graph::walk(
                &crate::memory::testing::reads_of(store),
                &[],
                &graph::GraphQuery {
                    select: graph::Selection {
                        fields: vec![graph::FieldFilter::anywhere(&value)],
                        ..graph::Selection::default()
                    },
                    ..graph::GraphQuery::default()
                },
            )
            .await
            .expect("a value filter is a selection")
            .objects
            .iter()
            .map(|o| o.entity.id.clone())
            .collect::<Vec<_>>()
        }
    };

    let found = holding(day).await;
    assert!(
        found.contains(&filed),
        "a value stored under a key was not found by asking for the value: {found:?}",
    );
    assert!(
        !found.contains(&spoken),
        "the same string sitting in a claim's prose matched, so this answers *written down \
         somewhere* rather than *held as a value*: {found:?}",
    );
    assert!(
        holding("2011-01-01").await.is_empty(),
        "a string nothing holds came back with objects, so the two reads above say nothing",
    );
}

/// **An edit's answer serves a claim's refs under the handles they answer
/// to**, the way a read does. The store keeps a ref as the permanent id of the
/// thing it points at, and an edit answered with that stored form: a caller
/// who wrote handles read back opaque ids.
///
/// Both halves: the edit's own answer, and a read after it, name the same
/// handles, so the answer is read against what the store serves rather than
/// against itself.
pub async fn an_edit_serves_refs_under_the_handles_they_answer_to<M: Memory>(store: &M) {
    let first = EntityId("thing:contract-edit-refs-first".into());
    let second = EntityId("thing:contract-edit-refs-second".into());
    let subject = EntityId::person("person:contract-edit-refs-subject");
    ensure(store, &first).await;
    ensure(store, &second).await;
    let written = capture(
        store,
        NewFact {
            refs: vec![first.clone(), second.clone()],
            ..NewFact::about(subject.clone(), "touches two things", date(2026, 8, 12))
        },
    )
    .await;
    assert_eq!(
        written.refs,
        vec![first.clone(), second.clone()],
        "the capture's own answer does not name the handles it was given: {written:?}",
    );

    let edited = edit(
        store,
        &written.address(),
        FactPatch {
            content: Some("touches the same two things".into()),
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        edited.refs,
        vec![first.clone(), second.clone()],
        "an edit answered with the stored form of a ref, not the handle: {edited:?}",
    );
    assert_eq!(
        read_back(store, &subject, &edited.id).await.refs,
        edited.refs,
        "the edit's answer and the read after it disagree about the refs",
    );
}

/// 🚨 **A rewrite can take the edge off, and one that does not mention
/// edges leaves it where it is.**
///
/// [`FactStatus`] says a disproved claim is rewritten to the negative
/// truth and stays active. Without a way to take the edge off, *was at the
/// fair* corrected to *was never at the fair* keeps an attendance edge
/// behind a sentence denying it, and the graph goes on answering the
/// question the claim no longer does.
///
/// **Both halves in one case, and the second is the load-bearing one.** A
/// build where every rewrite silently dropped the edge would pass the
/// clearing half and be a far worse defect than the one this fixes — a
/// caller correcting a typo would lose the link and never be told.
///
/// **And the walk, because that is the property a caller wants.** The
/// record read says the cell is empty; only the walk says the graph has
/// stopped answering through it.
pub async fn a_rewrite_can_take_the_edge_off_and_leaves_it_alone_otherwise<M: Memory>(store: &M) {
    let fair = EntityId("event:contract-unlinked-fair".into());
    let went = EntityId::person("person:contract-unlinked-attended");
    let never = EntityId::person("person:contract-unlinked-absent");
    ensure(store, &fair).await;

    let attending = |who: &EntityId| NewFact {
        edge: Some(Edge::new(EdgeShape::Attendance, fair.clone())),
        ..NewFact::about(who.clone(), "was at the fair", date(2026, 8, 10))
    };
    let stays = capture(store, attending(&went)).await;
    let wrong = capture(store, attending(&never)).await;

    // **The half that must not change.** A rewrite naming neither the shape
    // nor the object says nothing about edges, so the edge stands.
    let reworded = edit(
        store,
        &stays.address(),
        FactPatch {
            content: Some("was at the fair, all afternoon".into()),
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;
    assert!(
        reworded.edge.is_some(),
        "a rewrite that never mentioned edges took one off: {reworded:?}",
    );

    let corrected = edit(
        store,
        &wrong.address(),
        FactPatch {
            content: Some("was never at the fair — a different weekend".into()),
            clear_edge: true,
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;
    assert!(
        corrected.edge.is_none(),
        "the edge is still on a claim that now denies it: {corrected:?}",
    );
    // The rest of the patch still landed, so the empty cell is the argument
    // doing its work rather than the whole edit failing quietly.
    assert!(
        corrected.content.contains("never"),
        "the rewrite itself did not land: {corrected:?}",
    );
    assert_eq!(
        corrected.status,
        FactStatus::Active,
        "a disproved claim stays active — taking the edge off is not a retraction: \
         {corrected:?}",
    );
    assert_eq!(
        read_back(store, &never, &corrected.id).await.edge,
        None,
        "the empty cell did not survive the store",
    );

    // **The walk is the property.** The graph must stop answering through a
    // link the claim no longer draws, while the claim that still draws one
    // is still reached.
    let reached = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(fair.clone()),
                ..graph::Selection::default()
            },
            follow: Some(graph::Follow {
                along: graph::Along::Edge(EdgeShape::Attendance),
                direction: Some(graph::Direction::In),
                ..graph::Follow::hop()
            }),
            ..graph::GraphQuery::default()
        },
    )
    .await
    .expect("a walk from the fair")
    .objects;
    let guests: Vec<&EntityId> = reached[0].connected.iter().map(|o| &o.entity.id).collect();
    assert!(
        guests.contains(&&went),
        "the claim that still draws the edge stopped being reached: {guests:?}",
    );
    assert!(
        !guests.contains(&&never),
        "the walk still reaches somebody whose claim no longer points at the fair: \
         {guests:?}",
    );
}

/// 🚨 **A walk says when the claim behind a link was taken back — against
/// the store, through the retract verb.**
///
/// The resolver case proves the marker is computed. This proves it survives
/// the round trip: the status has to be written, stored and read back
/// before a walk can carry it, and a store that dropped it would answer the
/// resolver case identically.
///
/// **Marked, never filtered.** A link nobody stands behind and a link
/// nobody ever drew are different answers, and hiding the first would make
/// them one.
///
/// **Three reads, and each stops the others being vacuous:** the live link
/// unmarked says the marker is not on everything, the taken-back one marked
/// is the capability, and somebody no claim ever linked is reached by
/// neither.
pub async fn a_walk_marks_a_link_whose_claim_the_store_took_back<M: Memory>(store: &M) {
    let gathering = EntityId("event:contract-withdrawn-gathering".into());
    let stood = EntityId::person("person:contract-withdrawn-stood");
    let pulled = EntityId::person("person:contract-withdrawn-pulled");
    let apart = EntityId::person("person:contract-withdrawn-apart");
    ensure(store, &gathering).await;
    ensure(store, &apart).await;

    let attending = |who: &EntityId, said: &str| NewFact {
        edge: Some(Edge::new(EdgeShape::Attendance, gathering.clone())),
        ..NewFact::about(who.clone(), said, date(2026, 8, 10))
    };
    capture(store, attending(&stood, "was there")).await;
    let withdrawn = capture(store, attending(&pulled, "was there")).await;
    store
        .retract(
            &withdrawn.address(),
            Some("was never at it — a different evening"),
            date(2026, 8, 12),
            &other_caller(),
            None,
        )
        .await
        .expect("a claim that stands may be taken back");

    let walked = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(gathering.clone()),
                ..graph::Selection::default()
            },
            follow: Some(graph::Follow {
                along: graph::Along::Edge(EdgeShape::Attendance),
                direction: Some(graph::Direction::In),
                ..graph::Follow::hop()
            }),
            ..graph::GraphQuery::default()
        },
    )
    .await
    .expect("a walk from the gathering")
    .objects;
    let reached = &walked[0].connected;
    let marker = |who: &EntityId| {
        reached
            .iter()
            .find(|o| &o.entity.id == who)
            .unwrap_or_else(|| panic!("{who:?} was not reached at all: {reached:?}"))
            .via
            .as_ref()
            .expect("a reached object says how the walk got to it")
            .retracted
    };

    assert!(
        !marker(&stood),
        "the claim that stands draws a link nothing marks: {reached:?}",
    );
    assert!(
        marker(&pulled),
        "the claim the store took back is still reached, and the link says so: {reached:?}",
    );
    assert!(
        !reached.iter().any(|o| o.entity.id == apart),
        "somebody no claim ever linked is reached by neither, so the pair above is about the \
         claims rather than about a walk that returns every person: {reached:?}",
    );
}

/// **A declared reference key is walkable against the store**, and the
/// declaration it rests on comes out of that same store.
///
/// The claim about storage is the one the pure resolver cannot make: the
/// walk asks the store what has been declared, so a store that keeps a
/// declaration but does not hand it back leaves every relation unfollowable
/// while every unit test over the resolver stays green.
///
/// The negative is the same walk with the type declared as TEXT rather than
/// a reference — same records, same values, and no link — so a build that
/// walked any key holding a handle fails here.
/// **A trip records who came, and the record answers from either end.**
///
/// The trip keys say where and when, and nothing on them says who — so a
/// companion is a link rather than a key. It is drawn as `attendance` from
/// the person at the trip, which is the shape that already means "was at":
/// a link drawn the other way could only be `about`, which asserts a claim
/// nobody made, or `connection`, which says the nature of the link was not
/// recorded.
///
/// **Both questions come out of that one edge**, and both are asserted
/// here, because the walk carries its own direction: *who came on this
/// trip* is the edge walked inbound, and *which trips was this person on*
/// is the same edge walked outbound from the person. The second is the one
/// a change would break silently, since nothing else in the suite asks it
/// of a trip.
///
/// **More than two companions on one trip**, which is what a key could not
/// hold: a thing's fields fold to the newest write of each key, so a key
/// would keep the last companion and drop the rest. Three would pass an
/// implementation that keeps only a pair.
/// **The kinds are rows, and a shipped one is closed to a caller.**
///
/// Only a store can answer this: the set a process parses against is
/// loaded from these rows, so a store that cannot keep them is a store
/// where no handle resolves. The double keeps whatever it is handed, which
/// is why this belongs to the contract rather than to a unit test.
pub async fn the_kinds_are_rows_and_a_shipped_one_is_closed<M: Memory>(store: &M) {
    // The two steps a boot takes, in the order it takes them: write what
    // this build ships, then parse against what the store answers with.
    crate::memory::kinds::seed(store)
        .await
        .expect("the kinds are seeded");

    let held = store.declared_kinds().await.expect("the kinds read back");
    for shipped in crate::memory::kinds::SHIPPED {
        assert!(
            held.iter()
                .any(|(token, origin)| token == shipped && *origin == Origin::Shipped),
            "the store holds '{shipped}' as a kind the software ships: {held:?}",
        );
    }

    // **Re-seeding changes nothing**, which is what lets the boot write
    // them unconditionally.
    store
        .declare_kind("person", Origin::Shipped, Vec::new())
        .await
        .expect("the seed runs again");
    let after = store.declared_kinds().await.expect("the kinds read back");
    assert_eq!(
        held.len(),
        after.len(),
        "a second seed writes no second row: {after:?}",
    );

    // **A caller cannot take one over.** The refusal reads the row's own
    // origin, so nothing anywhere keeps a list of protected names.
    let refused = store
        .declare_kind("person", Origin::Declared, Vec::new())
        .await
        .expect_err("a caller cannot redeclare a kind the software ships");
    assert!(
        matches!(refused, MemoryError::InvalidEntity(_)),
        "the refusal says what is wrong rather than failing the store: {refused:?}",
    );
    // **The caller's own layer, and the same write lands in it.** A kind
    // of their own is theirs to declare, which is what the refusal above
    // is a refusal to do somewhere else rather than a refusal to do at
    // all.
    store
        .declare_kind("theta", Origin::Declared, Vec::new())
        .await
        .expect("a caller declares a kind of their own");

    // **Both answers out of ONE read.** The refusal alone passes on a
    // store that refuses every declaration there is; the caller's own row
    // alone passes on a store that refuses nothing.
    let held = store.declared_kinds().await.expect("the kinds read back");
    assert_eq!(
        held.iter()
            .find(|(token, _)| token == "person")
            .map(|(_, origin)| *origin),
        Some(Origin::Shipped),
        "the row it refused to take over is untouched: {held:?}",
    );
    assert_eq!(
        held.iter()
            .find(|(token, _)| token == "theta")
            .map(|(_, origin)| *origin),
        Some(Origin::Declared),
        "…and the same write under a name of the caller's own landed: {held:?}",
    );
}

/// **Keys a caller adds to a kind the software ships survive every start**
/// (rule 566). The start reconciles the build's own keys and nothing else.
///
/// One walk through the four things a start can do to a shipped kind: start
/// again as it was, start on a build that adds a shipped key, start on a build
/// that drops one, and start beside an addition nobody touched. **Each answer
/// is read from the keys the store reports for the kind**, so a store that
/// keeps the additions but loses the order, or keeps the order but loses the
/// additions, fails a different line. The refusals are in the same walk: a
/// caller cannot add a key the software already gives the kind, and a key the
/// build starts to ship takes the place of a caller's key of that name.
pub async fn a_callers_keys_on_a_shipped_kind_survive_every_start<M: Memory>(store: &M) {
    use crate::memory::types::Field;

    async fn keys_of_iota<M: Memory>(store: &M) -> Vec<String> {
        store
            .declared_types()
            .await
            .expect("the declarations read back")
            .into_iter()
            .find(|held| held.name == "iota")
            .map(|held| held.fields.into_iter().map(|field| field.key).collect())
            .unwrap_or_default()
    }
    let words = |keys: &[&str]| keys.iter().map(ToString::to_string).collect::<Vec<_>>();

    // A kind of the build's own, the way an older or newer build ships one.
    let shipped = vec![
        Field::new("gate_in", ValueType::Text),
        Field::new("gate_out", ValueType::Text),
        Field::new("from_day", ValueType::Date),
        Field::new("to_day", ValueType::Date),
    ];
    store
        .declare_kind("iota", Origin::Shipped, shipped.clone())
        .await
        .expect("the build declares its own keys");
    assert_eq!(
        keys_of_iota(store).await,
        words(&["gate_in", "gate_out", "from_day", "to_day"]),
        "the build's own keys, before anything is added",
    );

    // A caller adds two keys to the kind. The kind stays the software's.
    store
        .declare_kind(
            "iota",
            Origin::Declared,
            vec![
                Field::new("companions_note", ValueType::Text),
                Field::new("budget", ValueType::Number),
            ],
        )
        .await
        .expect("a caller adds keys to a kind the software ships");
    let kinds = store.declared_kinds().await.expect("the kinds read back");
    assert_eq!(
        kinds
            .iter()
            .find(|(token, _)| token == "iota")
            .map(|(_, origin)| *origin),
        Some(Origin::Shipped),
        "adding keys does not make the kind the caller's: {kinds:?}",
    );

    // **A cold start.** The build declares its own keys again.
    store
        .declare_kind("iota", Origin::Shipped, shipped.clone())
        .await
        .expect("the build declares its own keys again");
    assert_eq!(
        keys_of_iota(store).await,
        words(&[
            "gate_in",
            "gate_out",
            "from_day",
            "to_day",
            "companions_note",
            "budget"
        ]),
        "a start took a caller's keys away, or moved the build's",
    );

    // **A caller cannot add a key the software already gives the kind.**
    let refused = store
        .declare_kind(
            "iota",
            Origin::Declared,
            vec![Field::new("from_day", ValueType::Text)],
        )
        .await
        .expect_err("a shipped key is not a caller's to add");
    assert!(
        matches!(refused, MemoryError::InvalidEntity(_)),
        "the refusal says what is wrong rather than failing the store: {refused:?}",
    );
    assert_eq!(
        keys_of_iota(store).await.len(),
        6,
        "the refused call changed the kind",
    );

    // **An upgrade that adds a shipped key and drops another.**
    let mut upgraded: Vec<Field> = shipped
        .into_iter()
        .filter(|field| field.key != "to_day")
        .collect();
    upgraded.push(Field::new("packed_day", ValueType::Date));
    store
        .declare_kind("iota", Origin::Shipped, upgraded.clone())
        .await
        .expect("the next build declares its own keys");
    assert_eq!(
        keys_of_iota(store).await,
        words(&[
            "gate_in",
            "gate_out",
            "from_day",
            "packed_day",
            "companions_note",
            "budget"
        ]),
        "the upgrade did not add the new shipped key and drop the old one, or it lost an addition",
    );

    // **A caller declaring its additions again replaces its earlier ones** and
    // leaves the build's.
    store
        .declare_kind(
            "iota",
            Origin::Declared,
            vec![Field::new("budget", ValueType::Number)],
        )
        .await
        .expect("a caller declares its additions again");
    assert_eq!(
        keys_of_iota(store).await,
        words(&["gate_in", "gate_out", "from_day", "packed_day", "budget"]),
    );

    // **A build that starts to ship a key a caller added keeps one key**, the
    // build's, and the start does not stop.
    let mut taking = upgraded;
    taking.push(Field::new("budget", ValueType::Number));
    store
        .declare_kind("iota", Origin::Shipped, taking)
        .await
        .expect("a start never stops for a caller's key");
    assert_eq!(
        keys_of_iota(store).await,
        words(&["gate_in", "gate_out", "from_day", "packed_day", "budget"]),
        "the key is held once, as the build declares it",
    );
    let refused = store
        .declare_kind(
            "iota",
            Origin::Declared,
            vec![Field::new("budget", ValueType::Text)],
        )
        .await
        .expect_err("the key is the software's now");
    assert!(
        matches!(refused, MemoryError::InvalidEntity(_)),
        "{refused:?}"
    );
}

/// **A type's `must` turns a claim away when its fields do not meet it.**
///
/// One walk through what the rule does, each answer read from the store so a
/// store that keeps the rule but never applies it, or applies it and never
/// keeps it, fails a different line. The rule is `purpose = pledge` needing a
/// `witness` or a `receipt_note`.
///
/// - **A claim that does not meet it is refused**, naming the type, the rule as
///   written and the keys the rule asks for.
/// - **Any value counts, and a blank value does not**: the rule asks that a key
///   be carried, never what it says.
/// - **A claim with another purpose is untouched.**
/// - **An edit of a claim that already broke the rule is not refused** unless it
///   names a key the rule names, so a record written before the rule stays
///   repairable; an edit that fixes it lands.
/// - **A rule that does not read is refused when it is declared.**
pub async fn a_types_must_refuses_a_claim_that_does_not_meet_it<M: Memory>(store: &M) {
    // A type's rule is switched off in this release (rules 634 and 636); the case
    // runs again when it is switched on.
    if crate::memory::must::SWITCHED_OFF {
        return;
    }
    let subject = EntityId("thing:contract-must-card".into());
    ensure(store, &subject).await;
    let rule = "!(purpose = pledge) || witness || receipt_note";
    let keys = || {
        vec![
            Field::new("witness", ValueType::Text),
            Field::new("receipt_note", ValueType::Text),
        ]
    };
    let claim = |pairs: &[(&str, &str)]| NewFact {
        fields: pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        ..NewFact::about(subject.clone(), "a pledge", date(2026, 10, 1))
    };

    // A claim written while the type carried no rule, to be edited later.
    declare(store, DeclaredType::new("contract-must-pledge", keys())).await;
    let legacy = capture(store, claim(&[("purpose", "pledge")])).await;

    declare(
        store,
        DeclaredType::new("contract-must-pledge", keys()).with_must(rule),
    )
    .await;
    assert_eq!(
        read_type(store, "contract-must-pledge")
            .await
            .must
            .as_deref(),
        Some(rule),
        "the store did not keep the rule as it was written",
    );

    // A claim that does not meet it is refused, and says what it asks for.
    let refused = store.capture(claim(&[("purpose", "pledge")])).await;
    let Err(MemoryError::BreaksMust {
        subject: whose,
        name,
        rule: said,
        missing,
        ..
    }) = &refused
    else {
        panic!("a pledge with neither key must be refused, got {refused:?}");
    };
    assert_eq!(name, "contract-must-pledge");
    assert_eq!(whose, "thing:contract-must-card");
    assert_eq!(said, rule);
    assert_eq!(
        missing,
        &["witness".to_string(), "receipt_note".to_string()]
    );

    // A blank value is no value.
    let blank = store
        .capture(claim(&[("purpose", "pledge"), ("witness", "   ")]))
        .await;
    assert!(
        matches!(blank, Err(MemoryError::BreaksMust { .. })),
        "a blank witness must count as missing, got {blank:?}",
    );

    // Any value counts: the rule asks that the key be carried.
    capture(
        store,
        claim(&[("purpose", "pledge"), ("receipt_note", "see the log")]),
    )
    .await;
    // Another purpose is untouched, and so is a claim with none.
    capture(store, claim(&[("purpose", "memo")])).await;
    capture(store, claim(&[])).await;

    // An edit that leaves a claim as it already was is not refused.
    edit(
        store,
        &legacy.address(),
        FactPatch {
            details: Some("a pledge, with more words".into()),
            ..Default::default()
        },
    )
    .await;
    // An edit that names the purpose again is.
    let renamed = store
        .update_fact(
            &legacy.address(),
            FactPatch {
                fields: [("purpose".to_string(), "pledge".to_string())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    assert!(
        matches!(renamed, Err(MemoryError::BreaksMust { .. })),
        "naming the purpose on a claim that breaks the rule must be refused, got {renamed:?}",
    );
    // An edit that gives it what the rule asks lands.
    edit(
        store,
        &legacy.address(),
        FactPatch {
            fields: [("witness".to_string(), "the log".to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        },
    )
    .await;
    // And now that it meets the rule, an edit that takes the key off is refused.
    let taken = store
        .update_fact(
            &legacy.address(),
            FactPatch {
                clear_fields: vec!["witness".to_string()],
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    assert!(
        matches!(taken, Err(MemoryError::BreaksMust { .. })),
        "taking the only key off a claim that met the rule must be refused, got {taken:?}",
    );

    // **A caller who insists lands the claim with a written reason**, and a
    // reason of blanks is no reason. The store trusts the verb that checked the
    // token; the rule is lifted for that one write and for no other.
    let insisting = |reason: &str| NewFact {
        must_override: Some(crate::memory::must::Override {
            token: crate::memory::must::override_token(
                subject.as_str(),
                "contract-must-pledge",
                rule,
            ),
            reason: reason.to_string(),
        }),
        ..claim(&[("purpose", "pledge")])
    };
    let unreasoned = store.capture(insisting("   ")).await;
    assert!(
        matches!(unreasoned, Err(MemoryError::BreaksMust { .. })),
        "a blank reason must lift nothing, got {unreasoned:?}",
    );
    capture(store, insisting("the log was lost")).await;
    let after_override = store.capture(claim(&[("purpose", "pledge")])).await;
    assert!(
        matches!(after_override, Err(MemoryError::BreaksMust { .. })),
        "an override lifts one write and not the rule, got {after_override:?}",
    );
    edit(
        store,
        &legacy.address(),
        FactPatch {
            clear_fields: vec!["witness".to_string()],
            must_override: Some(crate::memory::must::Override {
                token: crate::memory::must::override_token(
                    &legacy.address().to_string(),
                    "contract-must-pledge",
                    rule,
                ),
                reason: "the log was lost".to_string(),
            }),
            ..Default::default()
        },
    )
    .await;

    // **An app's own record is exempt**: the engine composes it, and a rule
    // written for what bots say does not turn it away.
    capture(
        store,
        NewFact {
            app_stamp: Some(crate::app::AppStamp {
                app: "contract-app".into(),
                grant: "contract-grant".into(),
                received_at: "2026-10-01T00:00:00Z".into(),
            }),
            ..claim(&[("purpose", "pledge")])
        },
    )
    .await;

    // A rule that does not read is refused when it is declared.
    let unread = store
        .declare_type(
            DeclaredType::new("contract-must-unread", keys()).with_must("witness &&"),
            None,
        )
        .await;
    assert!(
        matches!(unread, Err(MemoryError::InvalidType(_))),
        "a rule that does not read must be refused at the declaration, got {unread:?}",
    );
}

/// **A token lifts the rule of the type whose refusal minted it, and a claim
/// that fails two rules is refused for them one at a time.** The refusal that
/// follows the first lifting carries the second rule's own token, and that token
/// lands the claim. **Paired**: a token for a rule the claim meets, a token of
/// another thing, and a reason of blanks each lift nothing.
pub async fn a_must_token_lifts_only_the_rule_it_names<M: Memory>(store: &M) {
    // A type's rule is switched off in this release (rules 634 and 636); the case
    // runs again when it is switched on.
    if crate::memory::must::SWITCHED_OFF {
        return;
    }
    use crate::memory::must::{Override, override_token};

    let subject = EntityId("thing:contract-must-card".into());
    ensure(store, &subject).await;
    let first_rule = "!(purpose = twin) || twin_alpha";
    let second_rule = "!(purpose = twin) || twin_beta";
    declare(
        store,
        DeclaredType::new(
            "contract-must-twin-alpha",
            vec![Field::new("twin_alpha", ValueType::Text)],
        )
        .with_must(first_rule),
    )
    .await;
    declare(
        store,
        DeclaredType::new(
            "contract-must-twin-beta",
            vec![Field::new("twin_beta", ValueType::Text)],
        )
        .with_must(second_rule),
    )
    .await;
    let claim = |override_with: Option<Override>| NewFact {
        fields: [("purpose".to_string(), "twin".to_string())]
            .into_iter()
            .collect(),
        must_override: override_with,
        ..NewFact::about(subject.clone(), "a twin", date(2026, 10, 1))
    };
    let insisting = |name: &str, rule: &str, reason: &str| Override {
        token: override_token(subject.as_str(), name, rule),
        reason: reason.to_string(),
    };
    let refused_for = |result: Result<Guarded<Fact>, MemoryError>| match result {
        Err(MemoryError::BreaksMust { name, .. }) => name,
        other => panic!("the claim must be refused, got {other:?}"),
    };

    assert_eq!(
        refused_for(store.capture(claim(None)).await),
        "contract-must-twin-alpha"
    );
    // The first token moves the refusal on to the second rule.
    let first = insisting("contract-must-twin-alpha", first_rule, "the log was lost");
    assert_eq!(
        refused_for(store.capture(claim(Some(first))).await),
        "contract-must-twin-beta"
    );
    // The paired negatives: nothing lifts for a thing the token was not minted
    // for, a reason of blanks, or a rule the claim does not fail.
    for foreign in [
        Override {
            token: override_token("thing:delta", "contract-must-twin-beta", second_rule),
            reason: "the log was lost".to_string(),
        },
        insisting("contract-must-twin-beta", second_rule, "   "),
        insisting("contract-must-twin-gamma", second_rule, "the log was lost"),
    ] {
        assert_eq!(
            refused_for(store.capture(claim(Some(foreign.clone()))).await),
            "contract-must-twin-alpha",
            "{foreign:?}",
        );
    }
    // The second rule's token lands the claim.
    let second = insisting("contract-must-twin-beta", second_rule, "the log was lost");
    capture(store, claim(Some(second))).await;
}

/// **A relative day in a rule counts from the caller's day**, the one a write
/// carries, and from the store's own only when it carries none. The claim is
/// filed under a day that is not the caller's, so the filing day is no stand-in.
pub async fn a_must_relative_day_counts_from_the_callers_day<M: Memory>(store: &M) {
    // A type's rule is switched off in this release (rules 634 and 636); the case
    // runs again when it is switched on.
    if crate::memory::must::SWITCHED_OFF {
        return;
    }
    let subject = EntityId("thing:contract-must-card".into());
    ensure(store, &subject).await;
    let rule = "!(purpose = dated) || due_by > today+1d";
    declare(
        store,
        DeclaredType::new(
            "contract-must-dated",
            vec![Field::new("due_by", ValueType::Date)],
        )
        .with_must(rule),
    )
    .await;
    let claim = |due: &str, day: jiff::civil::Date| NewFact {
        fields: [
            ("purpose".to_string(), "dated".to_string()),
            ("due_by".to_string(), due.to_string()),
        ]
        .into_iter()
        .collect(),
        must_day: Some(day),
        ..NewFact::about(subject.clone(), "a dated claim", date(2026, 1, 1))
    };
    // Two days past the caller's day meets the rule, whatever day the store is in.
    capture(store, claim("2026-10-03", date(2026, 10, 1))).await;
    // The paired negative: the caller's day itself does not.
    let same_day = store.capture(claim("2026-10-01", date(2026, 10, 1))).await;
    assert!(
        matches!(same_day, Err(MemoryError::BreaksMust { .. })),
        "a due day that is the caller's own does not pass 'after tomorrow', got {same_day:?}",
    );
    // Another caller's day moves the same value from meeting the rule to missing it.
    let later = store.capture(claim("2026-10-03", date(2026, 10, 2))).await;
    assert!(
        matches!(later, Err(MemoryError::BreaksMust { .. })),
        "the rule is counted from the day the call carries, got {later:?}",
    );
    // **An edit counts from its own caller's day as well.**
    let plain = capture(
        store,
        NewFact::about(subject.clone(), "a claim with no purpose", date(2026, 1, 1)),
    )
    .await;
    let dated = |day: jiff::civil::Date| FactPatch {
        fields: [
            ("purpose".to_string(), "dated".to_string()),
            ("due_by".to_string(), "2026-10-03".to_string()),
        ]
        .into_iter()
        .collect(),
        must_day: Some(day),
        ..Default::default()
    };
    let moved_on = store
        .update_fact(&plain.address(), dated(date(2026, 10, 2)), &other_caller())
        .await;
    assert!(
        matches!(moved_on, Err(MemoryError::BreaksMust { .. })),
        "an edit is counted from the day it carries, got {moved_on:?}",
    );
    edit(store, &plain.address(), dated(date(2026, 10, 1))).await;
}

/// **While a type's rule is switched off, a store that holds one refuses no
/// write because of it** (rules 634 and 636). The type is stored, as an upgraded
/// store holds it, and a claim that fails the rule is written, by capture and by
/// an edit. **Paired**: the case that declares the rule and expects the refusal
/// runs when the switch is on, so one of the two holds in every build.
pub async fn a_stored_must_refuses_no_write_while_it_is_switched_off<M: Memory>(store: &M) {
    if !crate::memory::must::SWITCHED_OFF {
        return;
    }
    let subject = EntityId("thing:contract-must-card".into());
    ensure(store, &subject).await;
    declare(
        store,
        DeclaredType::new(
            "contract-must-off",
            vec![Field::new("off_proof", ValueType::Text)],
        )
        .with_must("!(purpose = off) || off_proof"),
    )
    .await;
    let claim = NewFact {
        fields: [("purpose".to_string(), "off".to_string())]
            .into_iter()
            .collect(),
        ..NewFact::about(
            subject.clone(),
            "a claim the rule would turn away",
            date(2026, 10, 1),
        )
    };
    let written = capture(store, claim).await;
    edit(
        store,
        &written.address(),
        FactPatch {
            clear_fields: vec!["purpose".to_string()],
            ..Default::default()
        },
    )
    .await;
    edit(
        store,
        &written.address(),
        FactPatch {
            fields: [("purpose".to_string(), "off".to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        },
    )
    .await;
}

/// **A row the binary owns is reconciled on every boot, never upserted.**
///
/// The seed writes what this build ships. What it could not do was take
/// back what an OLDER build shipped: a kind dropped from the set sat on
/// every upgraded instance for ever, and nothing on the row said it was
/// the software's rather than the operator's.
///
/// **Three answers out of ONE read**, because each covers how the other
/// two pass on a build that is wrong. The reclaimed row alone passes on a
/// build that empties the table. The surviving caller's row alone passes
/// on a build that removes nothing. The shipped set alone passes on a
/// build that has never heard of an older one.
///
/// Only a store can answer this: the set a process parses against is
/// loaded from these rows, and the double keeps whatever it is handed.
pub async fn an_owned_kind_this_build_dropped_is_reclaimed<M: Memory>(store: &M) {
    // **What an older build shipped and this one does not.** The origin is
    // the whole marker: nothing else on the row says who wrote it.
    store
        .declare_kind("zeta", Origin::Shipped, Vec::new())
        .await
        .expect("an older build declares its own kinds");
    // **A caller's row of the same shape**, which reconciling must not
    // touch. Same table, same columns, one column different.
    store
        .declare_kind("eta", Origin::Declared, Vec::new())
        .await
        .expect("a caller declares a kind of their own");

    crate::memory::kinds::seed(store)
        .await
        .expect("the kinds are reconciled");

    let held = store.declared_kinds().await.expect("the kinds read back");
    assert!(
        !held.iter().any(|(token, _)| token == "zeta"),
        "the build stopped shipping 'zeta', so the instance stops holding it: {held:?}",
    );
    assert_eq!(
        held.iter()
            .find(|(token, _)| token == "eta")
            .map(|(_, origin)| *origin),
        Some(Origin::Declared),
        "…and the row the caller wrote is exactly where they left it: {held:?}",
    );
    for shipped in crate::memory::kinds::SHIPPED {
        assert!(
            held.iter()
                .any(|(token, origin)| token == shipped && *origin == Origin::Shipped),
            "…and this build's own set is whole, so reconciling removed \
             what left the set and nothing else: {held:?}",
        );
    }
}

pub async fn a_trip_records_who_came_and_answers_from_either_end<M: Memory>(store: &M) {
    let away = EntityId("event:contract-long-weekend".into());
    let home = EntityId("place:contract-harbour-end".into());
    let there = EntityId("place:contract-fjord-town".into());
    for id in [&away, &home, &there] {
        ensure(store, id).await;
    }
    let companions = [
        EntityId::person("person:contract-omicron"),
        EntityId::person("person:contract-sigma"),
        EntityId::person("person:contract-tau"),
        EntityId::person("person:contract-upsilon"),
    ];

    // The trip itself: the keys the shipped type names, so this is a trip
    // rather than any event that happens to have guests.
    capture(
        store,
        NewFact {
            fields: [
                ("departs_from".to_string(), home.to_string()),
                ("arrives_at".to_string(), there.to_string()),
                ("leaves_on".to_string(), "2026-05-01".to_string()),
                ("returns_on".to_string(), "2026-05-04".to_string()),
            ]
            .into_iter()
            .collect(),
            refs: Vec::new(),
            ..NewFact::about(away.clone(), "four days away", date(2026, 4, 1))
        },
    )
    .await;

    for who in &companions {
        ensure(store, who).await;
        capture(
            store,
            NewFact {
                edge: Some(Edge::new(EdgeShape::Attendance, away.clone())),
                ..NewFact::about(who.clone(), "came along", date(2026, 5, 1))
            },
        )
        .await;
    }

    // **Who came on this trip** — inbound, and the companions are reached
    // rather than named.
    let came = walked_from(store, &away, graph::Direction::In).await;
    for who in &companions {
        assert!(
            came.contains(who),
            "every companion hangs off the trip, and {who} does not: {came:?}",
        );
    }

    // **Which trips was this person on** — the same edge, outbound from the
    // person's end, which is the half nothing else asks.
    let went = walked_from(store, &companions[0], graph::Direction::Out).await;
    assert!(
        went.contains(&away),
        "the trip is reached from the companion it carried: {went:?}",
    );

    // **A trip nobody came on still reads back**, so recording companions
    // is something a trip may do rather than something it must.
    let alone = EntityId("event:contract-lone-crossing".into());
    ensure(store, &alone).await;
    capture(
        store,
        NewFact {
            fields: [
                ("departs_from".to_string(), home.to_string()),
                ("arrives_at".to_string(), there.to_string()),
            ]
            .into_iter()
            .collect(),
            refs: Vec::new(),
            ..NewFact::about(alone.clone(), "went by myself", date(2026, 6, 1))
        },
    )
    .await;
    let read = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(alone.clone()),
                ..graph::Selection::default()
            },
            ..graph::GraphQuery::default()
        },
    )
    .await
    .expect("a handle is a selection")
    .objects;
    assert_eq!(
        read.first().map(|o| &o.entity.id),
        Some(&alone),
        "a trip with no companions comes back as itself: {read:?}",
    );
    assert!(
        walked_from(store, &alone, graph::Direction::In)
            .await
            .is_empty(),
        "…and nobody is reached from it",
    );
}

/// The entities one attendance hop reaches from this one, in the direction
/// asked. The two directions are two questions, which is why the direction
/// is the argument.
async fn walked_from<M: Memory>(
    store: &M,
    from: &EntityId,
    direction: graph::Direction,
) -> Vec<EntityId> {
    let walked = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(from.clone()),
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
                along: graph::Along::Edge(EdgeShape::Attendance),
                direction: Some(direction),
                depth: 1,
                keeping: Vec::new(),
                fits_type: None,
            }),
            history: None,
            masked: Default::default(),
        },
    )
    .await
    .expect("a subject with a walk")
    .objects;
    walked
        .first()
        .map(|o| o.connected.iter().map(|c| c.entity.id.clone()).collect())
        .unwrap_or_default()
}

/// **A relation walk reads what a thing holds now for a key a record sets, and
/// each record for a key a claim keeps as its own.** The holder sets a list of
/// two, then a later record sets one of them alone: the walk out reaches the one
/// it holds, the walk in to the dropped one reaches nothing, and the walk in to
/// the held one reaches the holder. A second holder keeps the same key as its
/// own field on two records, and nothing folds that, so the walk reaches both.
pub async fn a_relation_walk_reads_what_a_thing_holds_now<M: Memory>(store: &M) {
    let holder = EntityId("thing:contract-walk-oak".into());
    let dropped = EntityId("thing:contract-walk-elm".into());
    let held = EntityId("thing:contract-walk-fir".into());
    let own = EntityId("thing:contract-walk-yew".into());
    for id in [&holder, &dropped, &held, &own] {
        ensure(store, id).await;
    }
    store
        .declare_type(
            DeclaredType::new(
                "contract-walk-needs",
                vec![Field::listing("needs", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("a declaration the store keeps");
    let needs = |value: String| -> std::collections::BTreeMap<String, String> {
        [("needs".to_string(), value)].into_iter().collect()
    };
    for (value, day) in [(format!("{dropped}, {held}"), 10), (held.to_string(), 11)] {
        capture(
            store,
            state(NewFact {
                fields: needs(value),
                ..NewFact::about(holder.clone(), "what the holder needs", date(2026, 8, day))
            }),
        )
        .await;
    }
    for (value, day) in [(dropped.to_string(), 10), (held.to_string(), 11)] {
        capture(
            store,
            NewFact {
                fields: needs(value),
                ..NewFact::about(own.clone(), "what this record names", date(2026, 8, day))
            },
        )
        .await;
    }
    let reached = |subject: &EntityId, direction: graph::Direction| {
        let subject = subject.clone();
        async move {
            let walked = graph::walk(
                &crate::memory::testing::reads_of(store),
                &[],
                &graph::GraphQuery {
                    select: graph::Selection {
                        subject: Some(subject),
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
                        along: graph::Along::Relation("needs".into()),
                        direction: Some(direction),
                        ..graph::Follow::hop()
                    }),
                    history: None,
                    masked: Default::default(),
                },
            )
            .await
            .expect("a subject with a walk")
            .objects;
            let mut ids: Vec<EntityId> = walked
                .first()
                .map(|o| o.connected.iter().map(|c| c.entity.id.clone()).collect())
                .unwrap_or_default();
            ids.sort();
            ids.dedup();
            ids
        }
    };
    assert_eq!(
        reached(&holder, graph::Direction::Out).await,
        vec![held.clone()],
        "the walk out reaches what the holder holds now"
    );
    assert_eq!(
        reached(&held, graph::Direction::In).await,
        vec![holder.clone(), own.clone()],
        "the walk in to a held item reaches the holder and the own-field record"
    );
    assert_eq!(
        reached(&dropped, graph::Direction::In).await,
        vec![own.clone()],
        "the walk in to the dropped item reaches only the record that keeps it as its own"
    );
    assert_eq!(
        reached(&own, graph::Direction::Out).await,
        {
            let mut both = vec![dropped.clone(), held.clone()];
            both.sort();
            both
        },
        "an own field is walked record by record"
    );
}

/// **On a store from before own fields stayed, a key sent as an own field
/// reaches its thing, so a relation walk reads what the thing holds now for it
/// too.** The holder writes a list of two as an own field, then a later record
/// writes one of them alone. The pair of
/// [`a_relation_walk_reads_what_a_thing_holds_now`]: run on a store built in the
/// old mode, in the fake and in the real store.
pub async fn a_relation_walk_reads_what_a_thing_holds_now_on_a_store_from_before_the_change<
    M: Memory,
>(
    store: &M,
) {
    let holder = EntityId("thing:contract-walk-oak".into());
    let dropped = EntityId("thing:contract-walk-elm".into());
    let held = EntityId("thing:contract-walk-fir".into());
    for id in [&holder, &dropped, &held] {
        ensure(store, id).await;
    }
    store
        .declare_type(
            DeclaredType::new(
                "contract-walk-needs",
                vec![Field::listing("needs", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("a declaration the store keeps");
    for (value, day) in [(format!("{dropped}, {held}"), 10), (held.to_string(), 11)] {
        capture(
            store,
            NewFact {
                fields: [("needs".to_string(), value)].into_iter().collect(),
                ..NewFact::about(holder.clone(), "what the holder needs", date(2026, 8, day))
            },
        )
        .await;
    }
    let reached = |subject: &EntityId, direction: graph::Direction| {
        let subject = subject.clone();
        async move {
            let walked = graph::walk(
                &crate::memory::testing::reads_of(store),
                &[],
                &graph::GraphQuery {
                    select: graph::Selection {
                        subject: Some(subject),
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
                        along: graph::Along::Relation("needs".into()),
                        direction: Some(direction),
                        ..graph::Follow::hop()
                    }),
                    history: None,
                    masked: Default::default(),
                },
            )
            .await
            .expect("a subject with a walk")
            .objects;
            let mut ids: Vec<EntityId> = walked
                .first()
                .map(|o| o.connected.iter().map(|c| c.entity.id.clone()).collect())
                .unwrap_or_default();
            ids.sort();
            ids.dedup();
            ids
        }
    };
    assert_eq!(
        reached(&holder, graph::Direction::Out).await,
        vec![held.clone()],
        "the walk out reaches what the holder holds now"
    );
    assert_eq!(
        reached(&held, graph::Direction::In).await,
        vec![holder.clone()],
        "the walk in to a held item reaches the holder"
    );
    assert!(
        reached(&dropped, graph::Direction::In).await.is_empty(),
        "the walk in to the dropped item reaches nothing"
    );
}

pub async fn a_declared_reference_key_is_walkable_against_the_store<M: Memory>(store: &M) {
    let owner = EntityId::person("person:contract-relation-owner");
    let held = EntityId("thing:contract-relation-held".into());
    ensure(store, &owner).await;
    ensure(store, &held).await;

    capture(
        store,
        state(NewFact {
            fields: [
                ("keeper".to_string(), owner.to_string()),
                ("since".to_string(), "2019-04-15".to_string()),
            ]
            .into_iter()
            .collect(),
            refs: Vec::new(),
            ..NewFact::about(held.clone(), "the one that is held", date(2026, 8, 10))
        }),
    )
    .await;

    let declare = |holds: ValueType| async move {
        store
            .declare_type(
                DeclaredType::new(
                    "contract-holding",
                    vec![
                        Field::required("keeper", holds),
                        Field::required("since", ValueType::Date),
                    ],
                ),
                None,
            )
            .await
            .expect("a declaration the store keeps");
    };
    let reached = |relation: &str| {
        let relation = relation.to_string();
        let subject = owner.clone();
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
                        facts: false,
                        prose: false,
                        stood_for: false,
                        counted: false,
                        status: None,
                    },
                    follow: Some(graph::Follow {
                        along: graph::Along::Relation(relation),
                        direction: Some(graph::Direction::In),
                        ..graph::Follow::hop()
                    }),
                    history: None,
                    masked: Default::default(),
                },
            )
            .await
        }
    };

    declare(ValueType::Text).await;
    reached("keeper")
        .await
        .expect_err("a key declared to hold text is no relation, whatever its value looks like");

    declare(ValueType::Reference).await;
    let found = reached("keeper")
        .await
        .expect("declared a reference, the key is a relation")
        .objects;
    let connected: Vec<&EntityId> = found[0].connected.iter().map(|o| &o.entity.id).collect();
    assert!(
        connected.contains(&&held),
        "the key walked inbound reaches what points at this object: {connected:?}",
    );

    // And the ordering the same declaration licenses, over a value that
    // survived storage rather than one this test still holds.
    let older = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                fields: vec![graph::FieldFilter::comparing(
                    "since",
                    crate::memory::types::Compare::Before,
                    "2020-01-01",
                )],
                ..graph::Selection::default()
            },
            ..graph::GraphQuery::default()
        },
    )
    .await
    .expect("a declared date licenses an ordering")
    .objects;
    assert!(
        older.iter().any(|o| o.entity.id == held),
        "the record stored before that date is selected by the ordering: {older:?}",
    );
}

/// **The kind a reference points at survives the store.**
///
/// A store keeps a declaration as one token, so a narrowing it can write
/// and not read back is a declaration that silently widens on the next
/// read — and every check that rests on it then passes a handle of any
/// kind. Only a store can answer for that, which is why this is a contract
/// case.
///
/// The unnarrowed reference is in the same type, because a store that read
/// every reference back as one kind would satisfy the first assertion
/// alone.
///
/// **One of the narrowings names the LONGEST kind, and that is not
/// decoration.** A declaration crosses to a store as one token —
/// `reference:` and the kind — so the kinds do not all cost the same
/// number of characters, and a cell wide enough for most of them holds a
/// declaration that reads back as any handle at all, or fails on the
/// write. A case that picks a short kind answers for the short kinds only.
pub async fn a_reference_keeps_the_kind_it_points_at<M: Memory>(store: &M) {
    store
        .declare_type(
            DeclaredType::new(
                "contract-stay",
                vec![
                    Field::pointing_at("venue", EntityKind::PLACE).needed(),
                    Field::pointing_at("part_of", EntityKind::PROJECT).needed(),
                    Field::required("booked_by", ValueType::Reference),
                ],
            ),
            None,
        )
        .await
        .expect("declaring a type of my own is accepted");

    let held = store
        .declared_types()
        .await
        .expect("the roster reads")
        .into_iter()
        .find(|t| t.name == "contract-stay")
        .expect("the store holds the type it just took");
    assert_eq!(
        held.field("venue").and_then(|f| f.points_at.clone()),
        Some(Kinds::one(EntityKind::PLACE)),
        "the narrowing came back off the store: {held:?}",
    );
    assert_eq!(
        held.field("part_of").and_then(|f| f.points_at.clone()),
        Some(Kinds::one(EntityKind::PROJECT)),
        "…and so did the one naming the longest kind, which is the token a cell sized for \
         the others cannot hold: {held:?}",
    );
    assert_eq!(
        held.field("booked_by").and_then(|f| f.points_at.clone()),
        None,
        "…and a reference that named no kind is still any handle: {held:?}",
    );
}

/// **Neither half may write over the other's keys.**
///
/// A kind's keys and a type's keys live in one place, so the name alone
/// cannot say which of the two wrote a row. Sharing the place is the model
/// working — a kind IS a schema — and taking the other side's keys is not:
/// a declaration that silently replaced them would move a kind's floor
/// from a verb nobody called.
///
/// **Both directions, because the two are separate checks and either can
/// go missing on its own.**
///
/// **The narrow reach is the point rather than a limitation.** It needs a
/// kind whose keys a CALLER declared: on a kind the software ships, the
/// origin check refuses the caller first, in both stores. So this is the
/// one door where the two halves can reach each other at all.
///
/// A contract case because a store answering this differently from the
/// double is what a case belonging to either alone cannot see.
pub async fn neither_half_writes_over_the_others_keys<M: Memory>(store: &M) {
    // ① A type may not take a kind's keys over.
    store
        .declare_kind(
            "handcart",
            Origin::Declared,
            vec![Field::required("load", ValueType::Number)],
        )
        .await
        .expect("a caller declares a kind that names a key");
    let refused = store
        .declare_type(
            DeclaredType::new("handcart", vec![Field::required("colour", ValueType::Text)]),
            None,
        )
        .await
        .expect_err("a type may not write over the keys of a kind of that name");
    assert!(
        matches!(refused, MemoryError::InvalidEntity(_)),
        "the declaration is what is wrong, not the store: {refused:?}",
    );

    // **…and the kind's keys are where they were.** Without this the case
    // passes against a store that refuses the declaration and replaces the
    // keys anyway.
    let held = store
        .declared_types()
        .await
        .expect("the roster reads")
        .into_iter()
        .find(|t| t.name == "handcart")
        .expect("the kind's keys are still held under its name");
    assert!(
        held.field("load").is_some() && held.field("colour").is_none(),
        "the kind kept its own keys and took none of the type's: {held:?}",
    );

    // ② And a kind may not take a type's keys over, which is the same rule
    // read from the other side.
    store
        .declare_type(
            DeclaredType::new(
                "contract-cartload",
                vec![Field::required("weighed_on", ValueType::Date)],
            ),
            None,
        )
        .await
        .expect("a caller declares a type of their own");
    let refused = store
        .declare_kind(
            "contract-cartload",
            Origin::Declared,
            vec![Field::required("load", ValueType::Number)],
        )
        .await
        .expect_err("a kind may not write over the keys of a type of that name");
    assert!(
        matches!(refused, MemoryError::InvalidEntity(_)),
        "the declaration is what is wrong, not the store: {refused:?}",
    );
    let held = store
        .declared_types()
        .await
        .expect("the roster reads")
        .into_iter()
        .find(|t| t.name == "contract-cartload")
        .expect("the type's keys are still held under its name");
    assert!(
        held.field("weighed_on").is_some() && held.field("load").is_none(),
        "the type kept its own keys and took none of the kind's: {held:?}",
    );
}

/// **A caller's type named after a kind governs nothing, and the kind's
/// own keys still govern everything.**
///
/// A kind's keys and a type's keys live in one place and are told apart by
/// who declared them. The fit guard selects a declaration whose NAME
/// matches the thing's kind, so a guard handed both halves as one list
/// reads a caller's type named `place` as the kind `place`'s schema — a
/// gate over a shipped kind, made with no new verb and with no verb to
/// undo it.
///
/// **The declaration itself stays legal.** A caller's schema may be named
/// after a kind, and a restart must not destroy it. What is wrong is the
/// lookup, so the halves are kept apart and the kind's keys reach the
/// guard as the kind's.
///
/// **A contract case because the two stores answered this differently.**
/// One read the halves apart and the other did not, and a case belonging
/// to either alone is a case that cannot see the difference. The tooth is
/// the value-type one on an ordinary write with no floor involved, which
/// is the widest blast radius and the one a fix aimed at fitting walks
/// past.
pub async fn a_type_named_after_a_kind_does_not_gate_that_kinds_writes<M: Memory>(store: &M) {
    // A shipped kind that names no key, so what governs a place here can
    // only be the caller's type below.
    let moes = EntityId("place:contract-tavern".into());
    ensure(store, &moes).await;
    store
        .declare_type(
            DeclaredType::new(
                "place",
                vec![Field::required("shadow_postcode", ValueType::Number)],
            ),
            None,
        )
        .await
        .expect("a caller's schema may be named after a kind");

    // **The write the shadow refused.** A place carrying a postcode that is
    // no number is an ordinary claim: nothing a caller declared governs it.
    capture(
        store,
        NewFact {
            fields: [("shadow_postcode".to_string(), "SW1A".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(moes.clone(), "the postcode is SW1A", date(2026, 8, 19))
        },
    )
    .await;

    // **The positive the negative rests on: a kind's OWN key still holds a
    // write to what it says.** Without this half the case passes against a
    // build whose fit guard reads nothing at all and lets everything
    // through.
    //
    // A shipped kind is used rather than a new one, for the reason the
    // cases above give: declaring a new kind fills the set this process
    // parses against.
    store
        .declare_kind(
            "pet",
            Origin::Shipped,
            vec![Field::required("pet_weight", ValueType::Number)],
        )
        .await
        .expect("a kind may name the keys its things keep");
    let helper = EntityId("pet:contract-the-heavy-one".into());
    ensure(store, &helper).await;
    let refused = store
        .capture(NewFact {
            fields: [("pet_weight".to_string(), "quite a lot".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(helper, "it weighs a fair bit", date(2026, 8, 19))
        })
        .await;
    let Err(MemoryError::BreaksType { name, key, .. }) = &refused else {
        panic!("a kind's own key must hold a write to what it says, got {refused:?}");
    };
    assert_eq!(name, "pet", "the refusal names the kind");
    assert_eq!(key, "pet_weight", "…and the key it wrote badly");
}

/// **A write cannot put a value on a thing that its type refuses — and
/// the same write against a thing that fits nothing is allowed.**
///
/// Holding a key badly is not holding it, so a value that breaks its key's
/// declaration drops the thing below the type exactly as taking the key
/// away would. The refusal is the floor rule reaching a second way of
/// losing a key, never a second rule.
///
/// Four beats, and the last three are what stop this becoming a gate: the
/// wrong-kinded handle is refused on a thing that IS a stay; the identical
/// write lands on a thing that fits nothing, which is what keeps a
/// half-described thing repairable; a key no type mentions is welcome on
/// the fitting thing, because strict is a floor; and the refused record is
/// unchanged afterwards.
///
/// A contract case because only a store can say whether the write was
/// refused AND the record kept.
pub async fn a_write_cannot_put_a_value_the_type_refuses<M: Memory>(store: &M) {
    // **A KIND, not a declared type.** What a write may take off a thing is
    // its kind's question: a declared type describes and holds nothing.
    store
        .declare_kind(
            "work",
            Origin::Shipped,
            vec![
                Field::pointing_at("stay_venue", EntityKind::PLACE).needed(),
                Field::required("stay_nights", ValueType::Number),
            ],
        )
        .await
        .expect("a kind may name the keys its things keep");
    // a shipped kind is used rather than a new one:
    // declaring a new kind fills the set this process parses against, and any
    // case beside this one that stands a store up empties it again.

    let moes = EntityId("place:contract-moes".into());
    let helper = EntityId("pet:contract-santas-little-helper".into());
    ensure(store, &moes).await;
    ensure(store, &helper).await;

    // A thing that fits: the venue is a place and the nights are a number.
    let stay = EntityId("work:contract-the-stay".into());
    let booked = capture(
        store,
        NewFact {
            fields: [
                ("stay_venue".to_string(), moes.to_string()),
                ("stay_nights".to_string(), "2".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(stay.clone(), "two nights booked", date(2026, 4, 18))
        },
    )
    .await;

    // ① The wrong kind on a thing that fits is refused, and the refusal
    // says which key and what it wanted.
    let refused = store
        .update_fact(
            &booked.address(),
            FactPatch {
                fields: [("stay_venue".to_string(), helper.to_string())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    let Err(MemoryError::BreaksType {
        name,
        key,
        wanted,
        value,
        ..
    }) = &refused
    else {
        panic!("a handle of the wrong kind must be refused, got {refused:?}");
    };
    assert_eq!(name, "work", "the refusal names the kind");
    assert_eq!(key, "stay_venue", "…and the key");
    assert_eq!(
        wanted, "reference:place",
        "…and what the key wanted, which `reference` alone could not say",
    );
    assert_eq!(value, &helper.to_string(), "…and what was actually sent");

    // ② The record is exactly as it was: a refusal writes nothing.
    assert_eq!(
        read_back(store, &stay, &booked.id)
            .await
            .fields
            .get("stay_venue")
            .map(String::as_str),
        Some(moes.to_string().as_str()),
        "the refused write left the record alone",
    );

    // ③ **The same write, on a thing that fits nothing.** It carries one of
    // the type's keys and not the other, so there is no fit to protect and
    // the store takes the value as written. Without this beat the case
    // above passes on a build that refuses every reference everywhere.
    let sketch = EntityId("event:contract-the-sketch".into());
    let jotted = capture(
        store,
        NewFact {
            fields: [("stay_venue".to_string(), moes.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(sketch.clone(), "somewhere, some time", date(2026, 4, 18))
        },
    )
    .await;
    store
        .update_fact(
            &jotted.address(),
            FactPatch {
                fields: [("stay_venue".to_string(), helper.to_string())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("a thing that fits nothing has nothing to protect")
        .written()
        .expect("…and the write lands");

    // ④ **Adding a key no type mentions is never refused**, on the thing
    // that does fit. Strict is a floor: a type says what must survive, not
    // what may be there.
    store
        .update_fact(
            &booked.address(),
            FactPatch {
                fields: [("stay_mood".to_string(), "quiet".to_string())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("a key beyond the type is welcome")
        .written()
        .expect("…and it lands");

    // ⑤ **The other door.** A thing's fields are every write on it folded,
    // so a NEW record carrying the same bad value takes the key on the
    // thing just as an edit does. Guarding only the edit would leave the
    // rule true of one verb and the thing broken by the other.
    let captured = store
        .capture(NewFact {
            fields: [("stay_venue".to_string(), helper.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(stay.clone(), "moved it, so they say", date(2026, 4, 19))
        })
        .await;
    assert!(
        matches!(&captured, Err(MemoryError::BreaksType { key, .. }) if key == "stay_venue"),
        "a capture carrying the wrong kind is refused too, got {captured:?}",
    );
    // …and the same capture against the thing that fits nothing lands, so
    // this cannot pass on a build where capture refuses every reference.
    store
        .capture(NewFact {
            fields: [("stay_venue".to_string(), helper.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(sketch.clone(), "or maybe there", date(2026, 4, 19))
        })
        .await
        .expect("a thing that fits nothing has nothing to protect")
        .written()
        .expect("…and the capture lands");
}

/// **A reference naming an entity nobody recorded is refused, the way a
/// missing edge object already is.**
///
/// A reference is a walkable link, so a value naming nothing is a link into
/// a node no question can reach — the same hole an edge into a missing
/// entity leaves, arrived at through a key instead of an edge. It comes
/// back blocked with candidates rather than as an error, because the repair
/// is the caller's and the near handles are what it needs.
///
/// **Only a value that is a HANDLE is asked about.** A reference key
/// holding a phrase is a value that fails its declaration, which is the
/// floor's business and not this one's — asking whether "the airport"
/// exists would refuse loose prose in the name of a link nobody drew.
///
/// The real target is written in the same shape, so this cannot pass on a
/// build that refuses every reference.
/// **A key declared to hold one of a named set refuses a value outside it,
/// and the set survives storage to say so.**
///
/// A contract case rather than a unit one, and the storage is the reason:
/// the values are part of the declaration, so a store that keeps the key
/// and drops its set narrows nothing. Every beat below passes on such a
/// store except the refusal itself.
pub async fn a_closed_set_refuses_a_write_outside_it<M: Memory>(store: &M) {
    // A shipped KIND, because what a write may put on a thing is its kind's
    // question. A declared type describes and governs nothing.
    store
        .declare_kind(
            "project",
            Origin::Shipped,
            vec![Field::one_of("project_stage", ["draft", "building", "done"]).needed()],
        )
        .await
        .expect("a kind may narrow a key to a named set");

    // ⓪ **The set came back off the store.** Read before anything is
    // written, so a failure here is storage rather than the guard.
    let held = store
        .declared_types()
        .await
        .expect("the declarations read back");
    let stage = held
        .iter()
        .find(|d| d.name == "project")
        .and_then(|d| d.field("project_stage"))
        .expect("the kind holds the key it declared");
    assert_eq!(
        stage.one_of.as_deref(),
        Some(["draft", "building", "done"].map(String::from).as_slice()),
        "the values are part of the declaration, so they survive storage",
    );

    // ① A member of the set lands.
    let sketch = EntityId("project:contract-the-sketchbook".into());
    ensure(store, &sketch).await;
    let opened = capture(
        store,
        NewFact {
            fields: [("project_stage".to_string(), "draft".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(sketch.clone(), "started it", date(2026, 4, 18))
        },
    )
    .await;

    // ② A value outside the set is refused, and the refusal NAMES the
    // values — `text` is what the key holds underneath and would tell a
    // caller nothing about a value that is text.
    let refused = store
        .update_fact(
            &opened.address(),
            FactPatch {
                fields: [("project_stage".to_string(), "shipped".to_string())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    let Err(MemoryError::BreaksType {
        name,
        key,
        wanted,
        value,
        ..
    }) = &refused
    else {
        panic!("a value outside the set must be refused, got {refused:?}");
    };
    assert_eq!(name, "project", "the refusal names the kind");
    assert_eq!(key, "project_stage", "…and the key");
    for allowed in ["draft", "building", "done"] {
        assert!(
            wanted.contains(allowed),
            "…and every value the caller may write: {wanted:?}",
        );
    }
    assert_eq!(value, "shipped", "…and what was actually sent");

    // ③ The record is exactly as it was: a refusal writes nothing.
    assert_eq!(
        read_back(store, &sketch, &opened.id)
            .await
            .fields
            .get("project_stage")
            .map(String::as_str),
        Some("draft"),
        "the refused write left the record alone",
    );

    // ④ **Another member lands on the same thing.** Without this the
    // refusal above passes on a build that refuses every write to the key.
    store
        .update_fact(
            &opened.address(),
            FactPatch {
                fields: [("project_stage".to_string(), "building".to_string())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("a value the set names is written")
        .written()
        .expect("…and the write lands");

    // ⑤ **A thing below the floor is refused NOTHING.** It carries no key
    // of this kind, so there is no fit to protect, and the same value the
    // fitting thing was refused is taken as written. That is what keeps a
    // messy record repairable.
    let jotted = EntityId("event:contract-the-jotting".into());
    ensure(store, &jotted).await;
    store
        .capture(NewFact {
            fields: [("project_stage".to_string(), "shipped".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(jotted.clone(), "somewhere in it", date(2026, 4, 18))
        })
        .await
        .expect("a thing with no fit to protect takes the value as written")
        .written()
        .expect("…and the write lands");
}

pub async fn a_reference_must_name_an_entity_that_exists<M: Memory>(store: &M) {
    store
        .declare_type(
            DeclaredType::new(
                "contract-loan",
                vec![Field::required("loaned_to", ValueType::Reference)],
            ),
            None,
        )
        .await
        .expect("declaring a type of my own is accepted");

    let borrower = EntityId("person:contract-milhouse".into());
    ensure(store, &borrower).await;
    let ledger = EntityId("thing:contract-the-ledger".into());
    ensure(store, &ledger).await;

    let missing = store
        .capture(NewFact {
            fields: [(
                "loaned_to".to_string(),
                "person:contract-nobody".to_string(),
            )]
            .into_iter()
            .collect(),
            ..NewFact::about(ledger.clone(), "lent it to somebody", date(2026, 5, 1))
        })
        .await
        .expect("a miss is an answer, not a failure");
    let Guarded::Blocked { attempted, .. } = &missing else {
        panic!("a reference to nobody must be blocked, got {missing:?}");
    };
    assert_eq!(
        attempted.as_str(),
        "person:contract-nobody",
        "the answer names the handle that missed",
    );

    // …and the same key naming somebody who exists goes straight through.
    store
        .capture(NewFact {
            fields: [("loaned_to".to_string(), borrower.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(ledger.clone(), "lent it to Milhouse", date(2026, 5, 2))
        })
        .await
        .expect("capture succeeds")
        .written()
        .expect("a reference to somebody real lands");

    // **The edit path names entities too.** A patch setting a reference key
    // is a write that names one, so it faces the same rule — otherwise the
    // link nobody could capture could still be edited into place.
    let lent = capture(
        store,
        NewFact {
            fields: [("loaned_to".to_string(), borrower.to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(ledger.clone(), "out on loan", date(2026, 5, 4))
        },
    )
    .await;
    let edited = store
        .update_fact(
            &lent.address(),
            FactPatch {
                fields: [(
                    "loaned_to".to_string(),
                    "person:contract-nobody".to_string(),
                )]
                .into_iter()
                .collect(),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("a miss is an answer, not a failure");
    assert!(
        matches!(&edited, Guarded::Blocked { attempted, .. }
                 if attempted.as_str() == "person:contract-nobody"),
        "an edit to a reference nobody recorded is blocked too, got {edited:?}",
    );

    // **A value that is no handle is not asked to exist.** It fails its
    // declaration and that is the floor's question; this thing fits no
    // type, so nothing refuses it and the note stays writable.
    let scrap = EntityId("thing:contract-the-scrap".into());
    ensure(store, &scrap).await;
    store
        .capture(NewFact {
            fields: [("loaned_to".to_string(), "somebody at the shop".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(scrap, "lent it to somebody, no idea who", date(2026, 5, 3))
        })
        .await
        .expect("capture succeeds")
        .written()
        .expect("a phrase under a reference key is messy, not a broken link");
}

/// **A field value that names another thing must name one that exists, under
/// whatever key it sits.**
///
/// A field whose value is a handle is a link whether or not a type declared the
/// key, and the walk draws it. A write that stored one naming nothing would
/// leave a link into a node nobody recorded, which is what an edge's object and
/// a declared reference key are already refused for.
///
/// **Five halves, and each alone passes on a store nobody wants.** A miss is
/// refused with the handle that missed, on capture and on an edit. The same key
/// naming a thing that exists lands, or the rule is a wall. A list of handles is
/// held to every item. And prose that merely looks like a handle stays prose: a
/// handle inside a longer sentence, and a list with an item that is no handle.
pub async fn a_field_naming_nothing_is_refused_under_any_key<M: Memory>(store: &M) {
    let ledger = EntityId("thing:contract-blocks-ledger".into());
    ensure(store, &ledger).await;
    let real = EntityId("work:contract-blocks-real".into());
    ensure(store, &real).await;
    let nobody = "work:contract-blocks-nobody";
    let on = |value: &str, said: &str| NewFact {
        fields: [("blocks".to_string(), value.to_string())]
            .into_iter()
            .collect(),
        ..NewFact::about(ledger.clone(), said, date(2026, 6, 1))
    };

    // A miss is refused, naming what missed.
    let missing = store
        .capture(on(nobody, "waits on work that is not recorded"))
        .await
        .expect("a miss is an answer, not a failure");
    assert!(
        matches!(&missing, Guarded::Blocked { attempted, .. } if attempted.as_str() == nobody),
        "a handle under an undeclared key that names nothing is blocked, got {missing:?}",
    );

    // The same key naming a thing that exists goes straight through.
    let landed = store
        .capture(on(real.as_str(), "waits on the real work"))
        .await
        .expect("capture succeeds")
        .written()
        .expect("a handle naming a real thing lands");

    // A list is held to every item: one missing item refuses the whole write.
    let listed_missing = store
        .capture(on(
            &format!("{}, {nobody}", real.as_str()),
            "waits on two things, one of them not recorded",
        ))
        .await
        .expect("a miss is an answer, not a failure");
    assert!(
        matches!(&listed_missing, Guarded::Blocked { attempted, .. } if attempted.as_str() == nobody),
        "an item of a list that names nothing blocks the list, got {listed_missing:?}",
    );

    // Prose that looks handle-like stays prose.
    for prose in [
        format!("held up by {nobody} until Friday"),
        format!("{}, and whatever else turns up", real.as_str()),
    ] {
        store
            .capture(on(&prose, "a note, not a link"))
            .await
            .expect("capture succeeds")
            .written()
            .expect("a value that is not a handle is not asked to exist");
    }

    // The edit path names things too.
    let edited = store
        .update_fact(
            &landed.address(),
            FactPatch {
                fields: [("blocks".to_string(), nobody.to_string())]
                    .into_iter()
                    .collect(),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("a miss is an answer, not a failure");
    assert!(
        matches!(&edited, Guarded::Blocked { attempted, .. } if attempted.as_str() == nobody),
        "an edit that sets a handle naming nothing is blocked too, got {edited:?}",
    );
}

/// **A handle under a key nobody declared follows the thing it names through a
/// rename.**
///
/// A field whose value is a handle is a link whatever its key. A link that
/// stored the spelling it was written in points at nothing after the target is
/// renamed, and at somebody else once the old name is taken. So the store keeps
/// the thing's permanent id and serves the handle it answers to now: the
/// folded fields, the claim read back, and the question who points here all
/// answer under the new handle, and they keep answering so when the old name is
/// taken by another thing. A list is held the same way, item by item, and a
/// value that only looks like a handle stays as it was written.
pub async fn a_handle_under_an_undeclared_key_follows_a_rename<M: Memory>(store: &M) {
    let was = EntityId("work:contract-follows-was".into());
    let now = EntityId("work:contract-follows-relocated".into());
    let other = EntityId("work:contract-follows-other".into());
    let holder = EntityId("thing:contract-follows-holder".into());
    for (id, name) in [
        (&was, "Contract Follows Original Work"),
        (&other, "Contract Follows Other"),
        (&holder, "Contract Follows Holder"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let held = capture(
        store,
        state(NewFact {
            fields: [
                ("blocks".to_string(), was.to_string()),
                ("waits_on".to_string(), format!("{was}, {other}")),
                ("note".to_string(), format!("held up by {was} today")),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(
                holder.clone(),
                "waits on the work before it moves",
                date(2026, 8, 1),
            )
        }),
    )
    .await;

    store
        .rename_entity(
            &was,
            &now,
            None,
            date(2026, 8, 2),
            crate::memory::Override::none(),
            None,
        )
        .await
        .expect("the rename lands")
        .written()
        .expect("nothing collides with the new handle");

    // **The freed name is taken by somebody else**, which is what a stored
    // spelling cannot survive: it would point at the newcomer.
    add(
        store,
        NewEntity::new(was.clone(), "Contract Follows Newcomer", "contract-fixture"),
    )
    .await;

    let fields = store.fields(&holder).await.expect("the fields read");
    assert_eq!(
        fields["blocks"],
        now.to_string(),
        "the folded field is served under the current handle: {fields:?}",
    );
    assert_eq!(
        fields["waits_on"],
        format!("{now}, {other}"),
        "and so is every item of a list: {fields:?}",
    );
    assert_eq!(
        fields["note"],
        format!("held up by {was} today"),
        "a handle inside a sentence is prose and is served as written: {fields:?}",
    );
    let facts = store.recall(&holder).await.expect("recall holder");
    let claim = facts
        .iter()
        .find(|fact| fact.address() == held.address())
        .expect("the claim is still there");
    assert_eq!(
        claim.fields["blocks"],
        now.to_string(),
        "the claim read back says the current handle: {:?}",
        claim.fields,
    );
    let pointing: Vec<String> = store
        .referring_to(&now)
        .await
        .expect("a store answers who points here")
        .iter()
        .map(|fact| fact.address().to_string())
        .collect();
    assert!(
        pointing.contains(&held.address().to_string()),
        "the holder is found from the renamed target: {pointing:?}",
    );
    let at_the_newcomer: Vec<String> = store
        .referring_to(&was)
        .await
        .expect("a store answers who points here")
        .iter()
        .map(|fact| fact.address().to_string())
        .collect();
    assert!(
        !at_the_newcomer.contains(&held.address().to_string()),
        "the holder does not follow the name to its new owner: {at_the_newcomer:?}",
    );
}

/// TEMPORARY(9.3.4) kept witness: W per backend: NotArchived on restore.
/// **An archived entity can be restored, and restoring moves nothing else.**
///
/// Archiving touches only the entity's own state: its claims, its edges and its
/// children stand as recorded. Restoring clears that state and says what it
/// cleared, and the entity is back in the default listing. Each half alone
/// passes on a store nobody wants: a restore that forgets the archive reason
/// leaves the history unwritable, and one that touched the claims or children
/// would be undoing more than was done.
pub async fn an_archived_entity_is_restored_and_nothing_else_moves<M: Memory>(store: &M) {
    let board = EntityId("project:contract-restore-board".into());
    let card = EntityId("work:contract-restore-card".into());
    add(
        store,
        NewEntity::new(board.clone(), "Contract Restore Board", "contract-fixture"),
    )
    .await;
    add(
        store,
        NewEntity {
            parent: Some(board.clone()),
            ..NewEntity::new(card.clone(), "Contract Restore Card", "contract-fixture")
        },
    )
    .await;
    let said = capture(
        store,
        NewFact::about(board.clone(), "the board holds the card", date(2026, 9, 1)),
    )
    .await;

    // Not archived yet: there is nothing to restore, and nothing is written.
    assert!(
        matches!(
            store.restore_entity(&board, None, None).await,
            Err(MemoryError::NotArchived { .. })
        ),
        "a restore of something that was never archived is refused"
    );

    store
        .archive_entity(&board, "wrong advice", None)
        .await
        .expect("the archive lands");
    let state = || async {
        store
            .list_entities(Some(EntityKind::PROJECT))
            .await
            .expect("the listing reads")
            .into_iter()
            .find(|e| e.id == board)
            .map(|e| e.archived.is_some())
    };
    assert_eq!(state().await, Some(true), "the archive is on the row");

    let (restored, was, _) = store
        .restore_entity(&board, None, None)
        .await
        .expect("the restore lands");
    assert!(restored.archived.is_none(), "{restored:?}");
    assert_eq!(was.reason, "wrong advice", "the archive it cleared is said");
    assert_eq!(state().await, Some(false), "the archive is off the row");
    assert!(
        store
            .recall(&board)
            .await
            .expect("recall reads")
            .iter()
            .any(|fact| fact.id == said.id),
        "the claims stood through the archive and the restore"
    );
    assert!(
        store
            .children(&board)
            .await
            .expect("children reads")
            .contains(&card),
        "so did the children"
    );

    // A second restore has nothing left to do; a name that answers to nothing
    // is a miss; and the cycle can go round again.
    assert!(matches!(
        store.restore_entity(&board, None, None).await,
        Err(MemoryError::NotArchived { .. })
    ));
    assert!(matches!(
        store
            .restore_entity(
                &EntityId("project:contract-restore-nobody".into()),
                None,
                None
            )
            .await,
        Err(MemoryError::UnknownEntity { .. })
    ));
    store
        .archive_entity(&board, "again", None)
        .await
        .expect("a restored entity can be archived again");
}

/// **A kind the code learned today survives the store.**
///
/// The store keeps a kind as a string and reads it back off the handle, so
/// a kind arriving in the enum needs nothing migrated — but that is a claim
/// **A write cannot drop a thing below a type it already fits — and the
/// same write against a thing that fits nothing is allowed.**
///
/// Three claims that only hold together. The refusal protects a thing that
/// IS something; the acceptance keeps a thing that is not something
/// repairable, which is the whole reason the check reads the result rather
/// than the change; and adding keys is never refused, because strict here
/// is a floor and not a ceiling.
///
/// A contract case rather than a domain one: what is under test is that a
/// STORE refuses the write and keeps the record, which only a store can
/// answer for.
pub async fn a_write_cannot_break_a_fit_that_already_exists<M: Memory>(store: &M) {
    // **A KIND, not a declared type.** What a write may take off a thing is
    // its kind's question: a thing is held to what its own kind names, and to nothing else.
    store
        .declare_kind(
            "org",
            Origin::Shipped,
            vec![
                Field::required("cost", ValueType::Number),
                Field::required("done_on", ValueType::Date),
                // **Optional, and never written on the thing below.** The
                // floor is the REQUIRED keys, so a thing holding those two
                // is at it whether or not this one is there. A guard
                // measured against every key a kind names would decide that
                // thing fits nothing and stop protecting it — which is the
                // failure the refusal below catches.
                Field::new("note", ValueType::Text),
            ],
        )
        .await
        .expect("a kind may name the keys its things keep");
    // a shipped kind is used rather than a new one, and `thing`
    // is left keyless for the case below that asks the other half.

    // A thing that fits: both REQUIRED keys, over two sittings, because
    // that is how things get written down. **It never holds the optional
    // one**, which is what makes the refusal below answer for the floor: a
    // guard measured against every key a kind names would decide this thing
    // fits nothing and let the required key go.
    let whole = EntityId("org:contract-fitting-thing".into());
    let costed = capture(
        store,
        state(NewFact {
            fields: [("cost".to_string(), "40".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(whole.clone(), "the annual service", date(2026, 4, 18))
        }),
    )
    .await;
    capture(
        store,
        state(NewFact {
            fields: [("done_on".to_string(), "2026-04-18".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(whole.clone(), "and it was done that day", date(2026, 4, 18))
        }),
    )
    .await;

    let refused = store
        .update_fact(
            &costed.address(),
            FactPatch {
                clear_fields: vec!["cost".to_string()],
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    let Err(MemoryError::BreaksFit { name, keys }) = &refused else {
        panic!("taking a key off a thing that fits must be refused, got {refused:?}");
    };
    assert_eq!(name, "org", "the refusal names the kind");
    assert!(
        keys.contains(&"cost".to_string()),
        "…and the key that would go: {keys:?}"
    );
    assert_eq!(
        read_back(store, &whole, &costed.id)
            .await
            .fields
            .get("cost")
            .map(String::as_str),
        Some("40"),
        "a refused write leaves the record exactly as it was"
    );

    // **The same write, against a thing that fits nothing: allowed.** A
    // thing with one of the two keys was never a service, so there is
    // nothing here to protect — and a rule that read the CHANGE rather
    // than the result would refuse this one too and leave the record
    // unrepairable.
    let partial = EntityId("org:contract-loose-record".into());
    let half = capture(
        store,
        state(NewFact {
            fields: [("cost".to_string(), "40".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(
                partial.clone(),
                "somebody wrote down a price",
                date(2026, 4, 18),
            )
        }),
    )
    .await;
    edit(
        store,
        &half.address(),
        FactPatch {
            clear_fields: vec!["cost".to_string()],
            ..Default::default()
        },
    )
    .await;
    assert!(
        !read_back(store, &partial, &half.id)
            .await
            .fields
            .contains_key("cost"),
        "a thing that fits nothing has nothing to protect, so the key goes"
    );

    // **Adding is never refused**, including a key no type names: the
    // floor is what a type asks for, and everything above it is welcome.
    let added = edit(
        store,
        &costed.address(),
        state_patch(FactPatch {
            fields: [
                ("cost".to_string(), "45".to_string()),
                ("mechanic".to_string(), "somebody at the yard".to_string()),
            ]
            .into_iter()
            .collect(),
            ..Default::default()
        }),
    )
    .await;
    assert_eq!(
        added.fields.get("mechanic").map(String::as_str),
        Some("somebody at the yard"),
        "a key no type mentions is welcome on a thing that fits one"
    );
    assert_eq!(added.fields.get("cost").map(String::as_str), Some("45"));
}

/// TEMPORARY(9.3.4) kept witness: W per backend: the retract path has no guard_fit_resolved call.
/// **Moving a record past is refused when it would break a fit; taking it
/// back is not.**
///
/// A supersede and a clear are the same act with two spellings — both take
/// a key out of what the thing carries, neither is ceremonious, and a rule
/// that refused one and served the other would read as arbitrary.
///
/// **Retraction is the other kind of write and is left alone.** It is
/// one-way, it is deliberate, and it says a record should never have been
/// written; refusing it because of what it costs a type would make a claim
/// somebody wants taken back impossible to take back. Guard the ordinary
/// writes, never the deliberate ones.
///
/// Both in one case, on one record, because each half passes on its own
/// against a build that refuses everything or nothing.
pub async fn a_supersede_that_breaks_a_fit_is_refused_and_a_retraction_is_not<M: Memory>(
    store: &M,
) {
    // **A KIND, not a declared type.** A supersede costs the thing a key,
    // and what a thing may not lose is what its own kind names.
    store
        .declare_kind(
            "topic",
            Origin::Shipped,
            vec![
                Field::required("season", ValueType::Text),
                Field::required("pitch_fee", ValueType::Number),
            ],
        )
        .await
        .expect("a kind may name the keys its things keep");
    // a shipped kind is used rather than a new one, for the reason
    // the case above gives.

    let held = EntityId("topic:contract-run-of-stalls".into());
    let seasonal = capture(
        store,
        state(NewFact {
            fields: [("season".to_string(), "summer".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(held.clone(), "the season it runs in", date(2026, 4, 18))
        }),
    )
    .await;
    capture(
        store,
        state(NewFact {
            fields: [("pitch_fee".to_string(), "14".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(held.clone(), "and what a pitch costs", date(2026, 4, 18))
        }),
    )
    .await;

    // Only active records fold, so moving this one past takes its key out
    // of what the thing carries — the same cost a clear has.
    let refused = store
        .update_fact(
            &seasonal.address(),
            FactPatch {
                status: Some(FactStatus::Archived),
                ..Default::default()
            },
            &other_caller(),
        )
        .await;
    let Err(MemoryError::BreaksFit { name, keys }) = &refused else {
        panic!("moving a record past must cost what a clear costs, got {refused:?}");
    };
    assert_eq!(name, "topic");
    assert!(keys.contains(&"season".to_string()), "{keys:?}");
    assert_eq!(
        read_back(store, &held, &seasonal.id).await.status,
        FactStatus::Active,
        "a refused write leaves the record where it was"
    );

    // **The same record, taken back: served.** Retraction is deliberate and
    // one-way, and a claim somebody wants taken back has to be takeable
    // back whatever it costs a type.
    let taken = store
        .retract(
            &seasonal.address(),
            Some("it was never so"),
            date(2026, 4, 19),
            &other_caller(),
            None,
        )
        .await
        .expect("a retraction is not refused by the fit guard");
    assert_eq!(taken.retracted.status, FactStatus::Archived);
    assert_eq!(
        read_back(store, &held, &seasonal.id).await.status,
        FactStatus::Archived,
        "…and the store kept it"
    );
}

/// 🚨 **A walk flags a link drawn by an archived claim, whichever way the
/// claim reached archived.**
///
/// Two roads to the same status: `retract` takes a claim back with no
/// replacement, and an ordinary `update_fact` marks a claim archived when a
/// later one replaces it. Before the two statuses collapsed, the walk's
/// marker only ever checked for the first — a link drawn by a claim archived
/// the second way came back unflagged, silently, which is the asymmetry the
/// collapse removes: one status, one check, both roads covered.
///
/// **Paired against a live claim in the same read**, because a marker that
/// fires on the archived attendee and stays off the live one is the only
/// shape that proves the check is reading the status rather than firing on
/// everything.
pub async fn a_walk_flags_a_link_drawn_by_a_claim_archived_through_an_ordinary_edit<M: Memory>(
    store: &M,
) {
    let party = EntityId("event:contract-archived-link-party".into());
    let moved_on = EntityId::person("person:contract-archived-link-moved-on");
    let still_going = EntityId::person("person:contract-archived-link-still-going");
    add(
        store,
        NewEntity::new(party.clone(), "The Archived Link Party", "the roster"),
    )
    .await;

    let mut attended = NewFact::about(moved_on.clone(), "went to the party", date(2026, 5, 1));
    attended.edge = Some(Edge::new(EdgeShape::Attendance, party.clone()));
    let archived_by_edit = capture(store, attended).await;
    edit(
        store,
        &archived_by_edit.address(),
        FactPatch {
            status: Some(FactStatus::Archived),
            ..Default::default()
        },
    )
    .await;

    let mut still_attends = NewFact::about(
        still_going.clone(),
        "is still going to the party",
        date(2026, 5, 1),
    );
    still_attends.edge = Some(Edge::new(EdgeShape::Attendance, party.clone()));
    capture(store, still_attends).await;

    let guests = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(party.clone()),
                ..graph::Selection::default()
            },
            follow: Some(graph::Follow {
                along: graph::Along::Edge(EdgeShape::Attendance),
                direction: Some(graph::Direction::In),
                ..graph::Follow::hop()
            }),
            ..graph::GraphQuery::default()
        },
    )
    .await
    .expect("a subject with a walk")
    .objects[0]
        .connected
        .clone();

    let via = |who: &EntityId| {
        guests
            .iter()
            .find(|o| &o.entity.id == who)
            .unwrap_or_else(|| panic!("{who} was not reached: {guests:?}"))
            .via
            .as_ref()
            .expect("a reached object says how the walk got to it")
    };
    assert!(
        via(&moved_on).retracted,
        "a link drawn by a claim archived through an ordinary edit was not flagged: {guests:?}",
    );
    assert!(
        !via(&still_going).retracted,
        "the live claim's link was flagged too, so the marker is not reading the status: \
         {guests:?}",
    );
}

/// **A declared type governs no write at all.**
///
/// A type is the QUERY vocabulary — how a caller asks which things answer a
/// shape. What may be taken off a thing is its KIND's question, and the two
/// were one function until this case existed: a thing that structurally
/// completed any declaration anybody had made became governed by it, with
/// nothing offered and nothing switched on.
///
/// **On its own this case proves nothing**, and it must be read beside
/// [`a_write_cannot_break_a_fit_that_already_exists`], which holds the
/// other half. Delete the fit guard outright and this one still passes —
/// "no write is refused" is exactly what a build with no guard does. Only
/// the kind half can tell the two apart.
///
/// A contract case rather than a domain one: what is under test is that a
/// STORE takes the write and the key is gone afterwards, which only a store
/// can answer for.
pub async fn a_declared_type_with_no_must_governs_no_write<M: Memory>(store: &M) {
    store
        .declare_type(
            DeclaredType::new(
                "contract-vocabulary",
                vec![
                    Field::required("cost", ValueType::Number),
                    Field::required("done_on", ValueType::Date),
                ],
            ),
            None,
        )
        .await
        .expect("declaring a type of my own is accepted");

    // A THING carrying every key that type names. Its kind is `thing`, and
    // `thing` names no keys, so nothing here is governed however completely
    // it answers the vocabulary.
    let answers = EntityId("thing:contract-vocabulary-answerer".into());
    let costed = capture(
        store,
        NewFact {
            fields: [
                ("cost".to_string(), "40".to_string()),
                ("done_on".to_string(), "2026-04-18".to_string()),
            ]
            .into_iter()
            .collect(),
            ..NewFact::about(answers.clone(), "the annual service", date(2026, 4, 18))
        },
    )
    .await;

    edit(
        store,
        &costed.address(),
        FactPatch {
            clear_fields: vec!["cost".to_string()],
            ..Default::default()
        },
    )
    .await;
    assert!(
        !read_back(store, &answers, &costed.id)
            .await
            .fields
            .contains_key("cost"),
        "a declared type is a vocabulary to ask with, so it takes nothing away from a \
         caller: the key goes",
    );
}

/// The slugs of the things whose stored fields satisfy `keep`, in the order given.
async fn kept_by<M: Memory>(
    store: &M,
    things: &[(EntityId, Vec<(&str, &str)>)],
    keep: impl Fn(&std::collections::BTreeMap<String, String>) -> bool,
) -> Vec<String> {
    let mut kept = Vec::new();
    for (id, _) in things {
        let held = store.fields(id).await.expect("the store answers");
        if keep(&held) {
            kept.push(id.slug().to_string());
        }
    }
    kept
}

/// **A filter tree gives the same answer from every store.** Three things hold a
/// status, and one of them a comma-list and a number. The tree is evaluated on
/// what the store says each holds, and on what its records say, and the walk
/// that recall uses answers the same filters through the same tree. A fake and a
/// real store that folded differently would give different answers here.
pub async fn a_filter_tree_gives_the_same_answer_from_every_store<M: Memory>(store: &M) {
    use crate::memory::filter::Filter;
    use crate::memory::types::Compare;

    let things = [
        (
            EntityId("thing:contract-filter-gamma".into()),
            vec![
                ("status", "now"),
                ("touches", "essay.rs, skills.rs"),
                ("size", "10"),
            ],
        ),
        (
            EntityId("thing:contract-filter-delta".into()),
            vec![("status", "next"), ("size", "2")],
        ),
        (
            EntityId("thing:contract-filter-epsilon".into()),
            vec![("status", "done")],
        ),
        // A thing that holds no status at all.
        (
            EntityId("thing:contract-filter-statusless".into()),
            vec![("filtered_note", "holds no status")],
        ),
    ];
    for (id, fields) in &things {
        capture(
            store,
            NewFact {
                fields: fields
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
                // The thing holds the keys the claim names in `sets`; the claim
                // keeps all of them as its own, which the record questions read.
                sets: fields.iter().map(|(key, _)| key.to_string()).collect(),
                ..NewFact::about(id.clone(), "where it stands", date(2026, 10, 1))
            },
        )
        .await;
    }
    let any = Filter::Any(vec![
        Filter::equals("status", "now"),
        Filter::equals("status", "next"),
    ]);
    assert_eq!(
        kept_by(store, &things, |held| any.holds(held)).await,
        ["contract-filter-gamma", "contract-filter-delta"]
    );
    // Not is the complement, so it keeps the thing with no status; != asks that
    // the key is held, so it does not.
    let not_done = Filter::negated(Filter::equals("status", "done"));
    assert_eq!(
        kept_by(store, &things, |held| not_done.holds(held)).await,
        [
            "contract-filter-gamma",
            "contract-filter-delta",
            "contract-filter-statusless"
        ]
    );
    let differs = Filter::not_equals("status", "done");
    assert_eq!(
        kept_by(store, &things, |held| differs.holds(held)).await,
        ["contract-filter-gamma", "contract-filter-delta"]
    );
    let skills = Filter::contains("touches", "skills.rs");
    assert_eq!(
        kept_by(store, &things, |held| skills.holds(held)).await,
        ["contract-filter-gamma"]
    );
    let piece = Filter::contains("touches", "skills");
    assert!(
        kept_by(store, &things, |held| piece.holds(held))
            .await
            .is_empty(),
        "a piece of an item is not an item"
    );
    let larger = Filter::comparing("size", Compare::Greater, "5");
    assert_eq!(
        kept_by(store, &things, |held| larger.holds(held)).await,
        ["contract-filter-gamma"],
        "ten is greater than five and two is not, however the strings sort"
    );

    // Asked of records, the tree is answered by one record.
    let record = Filter::All(vec![
        Filter::equals("status", "now"),
        Filter::contains("touches", "essay.rs"),
    ]);
    let mut by_record = Vec::new();
    for (id, _) in &things {
        let facts = store.recall(id).await.expect("the store answers");
        if record.held_by_a_record(facts.iter().map(|fact| &fact.fields)) {
            by_record.push(id.slug().to_string());
        }
    }
    assert_eq!(by_record, ["contract-filter-gamma"]);

    // The walk recall uses evaluates its key filters through the same tree.
    let walked = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                kind: Some(EntityKind::THING),
                fields: vec![graph::FieldFilter::holding("status", "now")],
                ..graph::Selection::default()
            },
            include: graph::Include {
                facts: false,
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
    .expect("a kind and a key is a selection");
    let ours: Vec<&str> = walked
        .objects
        .iter()
        .map(|object| object.entity.id.slug())
        .filter(|slug| slug.starts_with("contract-filter-"))
        .collect();
    assert_eq!(ours, ["contract-filter-gamma"]);
}

/// **A thing reads back as one dense row: every write on it, folded, the
/// newest write of each key winning.**
///
/// What a thing IS gets written down over several sittings, so the answer
/// to "what is this" is the fold and not the list of sittings. A caller
/// handed the records and left to fold them itself is a caller doing
/// jojobot's job.
///
/// **The row is there whether or not the records are**, which is the half
/// that cannot be tested against the records alone: a fold taken from the
/// shipped list would come back empty on exactly the call that asked for
/// the dense answer and nothing else.
///
/// **And it folds over ALL the thing's records rather than the kept ones.**
/// A filter chooses which objects come back; it does not change what each
/// one is.
pub async fn a_thing_reads_back_as_its_fields_folded<M: Memory>(store: &M) {
    let subject = EntityId("thing:contract-folded-thing".into());
    let sittings = [
        [("weight", "11"), ("wheel", "700c")],
        // The second sitting adds a key and writes one of the first
        // sitting's again — the newest write is what the thing holds now.
        [("weight", "12"), ("gears", "22")],
    ];
    for fields in sittings {
        capture(
            store,
            state(NewFact {
                fields: fields
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
                ..NewFact::about(subject.clone(), "a sitting at the bench", date(2026, 4, 18))
            }),
        )
        .await;
    }

    let dense = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(subject.clone()),
                ..graph::Selection::default()
            },
            include: graph::Include {
                facts: false,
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
    .objects;
    let object = &dense[0];
    assert_eq!(
        object.fields,
        [
            ("gears".to_string(), "22".to_string()),
            ("weight".to_string(), "12".to_string()),
            ("wheel".to_string(), "700c".to_string()),
        ]
        .into_iter()
        .collect(),
        "one row, one value per key, the newest write winning"
    );
    assert!(
        object.facts.is_empty(),
        "…and the records themselves were not asked for: {:?}",
        object.facts
    );

    // The other half, and the positive the negative above rests on: asking
    // for the records still gets every one of them, each addressed.
    let whole = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(subject.clone()),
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
    .objects;
    assert_eq!(
        whole[0].facts.len(),
        2,
        "the sittings are still reachable: {:?}",
        whole[0].facts
    );
    assert_eq!(
        whole[0].fields, object.fields,
        "and the row does not change with them"
    );
    assert!(
        whole[0]
            .facts
            .iter()
            .all(|f| f.address().home == subject && f.address().local.ordinal().is_some()),
        "every record keeps the address that makes it editable: {:?}",
        whole[0].facts
    );
}

/// **What a thing holds is the newest WRITE of a key, never the newest
/// RECORD carrying it.**
///
/// The two orders agree until a key lives on more than one record and the
/// OLDER record is edited afterwards. Then the edit is the newest write of
/// that key on that thing while the record it landed in is still the older
/// one — and a fold that ranked records by their id answers with the value
/// the edit replaced. The agent edits a claim, is told it worked, reads it
/// back on the record and in the history, and every reader of "what the
/// thing IS" keeps serving the stale value.
pub async fn the_newest_write_wins_however_old_the_record_it_landed_in<M: Memory>(store: &M) {
    let subject = EntityId("thing:contract-edited-older-record".into());
    let older = capture(
        store,
        state(NewFact {
            fields: [("ridden_km".to_string(), "10".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "the first sitting", date(2026, 4, 18))
        }),
    )
    .await;
    capture(
        store,
        state(NewFact {
            fields: [("ridden_km".to_string(), "20".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "the second sitting", date(2026, 4, 19))
        }),
    )
    .await;
    let edited = edit(
        store,
        &older.address(),
        state_patch(FactPatch {
            fields: [("ridden_km".to_string(), "30".to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        }),
    )
    .await;
    // The three surfaces that must agree, and the reason the third one
    // disagreeing is not a footnote: the record says the edit landed, the
    // history says it is the newest write, so a thing still holding the
    // value it replaced is the same data read two ways and answering twice.
    assert_eq!(
        edited.fields.get("ridden_km").map(String::as_str),
        Some("30"),
        "the edited record reads back changed, which is the surface"
    );
    assert_eq!(
        store
            .history(&subject, "ridden_km")
            .await
            .expect("history should succeed")
            .last()
            .map(|w| w.value.as_deref()),
        Some(Some("30")),
        "…and the edit is the newest write in the substrate"
    );
    assert_eq!(
        thing_fields(store, &subject)
            .await
            .get("ridden_km")
            .map(String::as_str),
        Some("30"),
        "…so it is what the thing holds, though its record was written first"
    );
}

/// **A deadline written on a claim about a person, because the claim describes
/// one occasion, must not make the person owed.**
///
/// What is owed is found by the keys a thing holds, never by its kind, so a key
/// that passed from a claim onto the person it is about would make the person owed
/// after that day: one occasion's deadline would become the person's. A claim's
/// keys stay on the claim, and this holds that.
///
/// **Three answers, and each covers how the others pass on a build that is
/// wrong.** The claim still reads back with its deadline, which says the write
/// landed and the key was not simply refused. The same key in a bare map IS
/// owed after its day, which says the read understands the key and the negative
/// below is not passing because nothing is ever owed. And the person, whose
/// folded fields are what the owed read is handed, is not owed once the day has
/// passed.
///
/// **It states only the outcome and not a mechanism**: a build that stops the key
/// at the claim passes, and so would one that gave a person a way to say which
/// keys are theirs.
pub async fn a_deadline_on_a_claim_about_a_person_does_not_make_the_person_owed<M: Memory>(
    store: &M,
) {
    let person = EntityId::person("person:contract-occasion-deadline");
    let day = date(2026, 6, 1);
    let after = date(2026, 6, 2);
    let deadline = (crate::attention::RUNS_OUT.to_string(), day.to_string());

    let claim = capture(
        store,
        NewFact {
            fields: [deadline.clone()].into(),
            ..NewFact::about(
                person.clone(),
                "has a coupon in the drawer for one visit",
                date(2026, 5, 1),
            )
        },
    )
    .await;

    // The claim keeps the deadline it was written with.
    let read = store
        .recall(&person)
        .await
        .expect("recall should succeed")
        .into_iter()
        .find(|f| f.id == claim.id)
        .expect("the claim reads back");
    assert_eq!(
        read.fields.get(crate::attention::RUNS_OUT),
        Some(&deadline.1),
        "the deadline on the claim did not survive the write"
    );

    // The control: the read owes this key after its day, over a bare map.
    let carriers = crate::attention::shipped();
    let carriers: Vec<&dyn crate::attention::Carrier> =
        carriers.iter().map(|c| c.as_ref()).collect();
    let bare: std::collections::BTreeMap<String, String> = [deadline].into();
    assert!(
        crate::attention::owed(&carriers, &bare).owed_on(after),
        "the owed read does not understand `runs_out`, so the answer below means nothing"
    );

    // The defect: the person, whose folded fields the owed read is handed.
    let folded = store.fields(&person).await.expect("fields should succeed");
    assert!(
        !crate::attention::owed(&carriers, &folded).owed_on(after),
        "a person is owed because ONE claim about them carries a deadline for one occasion: {folded:?}"
    );
}

/// **A cleared key stays cleared, and an older record does not put it
/// back.**
///
/// A clear is a write like any other — the newest one — so it takes the key
/// off the THING and not merely off the record that carried it. A fold
/// ranking records would find the key gone from the newest record, fall
/// back to an older one, and resurrect a value nobody wrote back.
pub async fn a_cleared_key_is_not_resurrected_by_an_older_record<M: Memory>(store: &M) {
    let subject = EntityId("thing:contract-cleared-key".into());
    capture(
        store,
        state(NewFact {
            fields: [("chain_wear".to_string(), "9".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "the first sitting", date(2026, 4, 18))
        }),
    )
    .await;
    let newer = capture(
        store,
        state(NewFact {
            fields: [("chain_wear".to_string(), "11".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "the second sitting", date(2026, 4, 19))
        }),
    )
    .await;
    edit(
        store,
        &newer.address(),
        FactPatch {
            clear_fields: vec!["chain_wear".to_string()],
            ..Default::default()
        },
    )
    .await;

    let held = thing_fields(store, &subject).await;
    assert!(
        !held.contains_key("chain_wear"),
        "the key was taken off the thing and stayed off: {held:?}"
    );
}

/// **A clear names what the ADDRESSED RECORD must not carry.** Naming a key
/// that record never carried changes nothing — not the record, and not the
/// thing.
///
/// The contract a caller reads says the patch describes the record, so an
/// agent tidying one record's keys has no reason to expect another
/// record's to move. A clear that reached past its address would take the
/// key off the THING while every surface the caller can see stayed
/// identical: the receipt is the edited record's own projection, which
/// never carried the key, and the record that did still reads it back on a
/// plain recall. Only the fold would know, and nothing told the caller to
/// look there.
pub async fn clearing_a_key_the_record_never_carried_changes_nothing<M: Memory>(store: &M) {
    let subject = EntityId("thing:contract-clear-off-address".into());
    capture(
        store,
        state(NewFact {
            fields: [("shipping_weight".to_string(), "10".to_string())]
                .into_iter()
                .collect(),
            ..NewFact::about(subject.clone(), "weighed at the bench", date(2026, 4, 18))
        }),
    )
    .await;
    let bare = capture(
        store,
        NewFact::about(subject.clone(), "rode it home", date(2026, 4, 19)),
    )
    .await;

    let receipt = edit(
        store,
        &bare.address(),
        FactPatch {
            clear_fields: vec!["shipping_weight".to_string()],
            ..Default::default()
        },
    )
    .await;

    assert!(
        !receipt.fields.contains_key("shipping_weight"),
        "the addressed record did not carry the key and still does not: {:?}",
        receipt.fields
    );
    assert_eq!(
        thing_fields(store, &subject)
            .await
            .get("shipping_weight")
            .map(String::as_str),
        Some("10"),
        "…and the record that DOES carry it keeps it on the thing"
    );
    assert_eq!(
        store
            .history(&subject, "shipping_weight")
            .await
            .expect("history should succeed")
            .last()
            .map(|w| w.value.as_deref()),
        Some(Some("10")),
        "…because a clear the record never needed wrote nothing at all"
    );
}

/// **A history longer than the window comes back cut, and says how much
/// exists.**
///
/// The read whose job is the small answer must not be able to flood the
/// caller it serves. The total is what makes the cut honest: it says how
/// many writes are there without handing them over.
///
/// Both ends of the rule in one case, because a cap that always fires is
/// indistinguishable from one that never does: a history inside the window
/// comes back whole, with nothing left out.
pub async fn a_long_history_is_cut_to_its_newest_and_says_how_many<M: Memory>(store: &M) {
    let subject = EntityId("thing:contract-long-history".into());
    let written = graph::WRITES_SHOWN + 5;
    for nth in 1..=written {
        capture(
            store,
            state(NewFact {
                fields: [("weight".to_string(), nth.to_string())]
                    .into_iter()
                    .collect(),
                ..NewFact::about(subject.clone(), "weighed at the bench", date(2026, 4, 18))
            }),
        )
        .await;
    }
    let asking = |key: &str| {
        let key = key.to_string();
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
                        facts: false,
                        prose: false,
                        stood_for: false,
                        counted: false,
                        status: None,
                    },
                    follow: None,
                    history: Some(graph::History::of(&key)),
                    masked: Default::default(),
                },
            )
            .await
            .expect("a handle is a selection")
            .objects
        }
    };

    let found = asking("weight").await;
    let history = found[0]
        .history
        .as_ref()
        .expect("the query named a key, so the object carries its writes");
    assert_eq!(
        history.total, written,
        "the answer says how many writes exist"
    );
    assert_eq!(
        history.writes.len(),
        graph::WRITES_SHOWN,
        "…and hands back a window rather than all of them"
    );
    assert_eq!(history.elided(), 5, "…and how many it left out");
    assert_eq!(
        history
            .writes
            .iter()
            .map(|w| w.value.as_deref())
            .collect::<Vec<_>>(),
        (6..=written)
            .map(|nth| nth.to_string())
            .collect::<Vec<_>>()
            .iter()
            .map(|v| Some(v.as_str()))
            .collect::<Vec<_>>(),
        "the window is the NEWEST writes, still oldest first inside it"
    );

    // A key written a handful of times is untouched by any of this, and
    // says nothing was left out.
    let short = EntityId("thing:contract-short-history".into());
    for nth in 1..=3 {
        capture(
            store,
            state(NewFact {
                fields: [("cost".to_string(), nth.to_string())]
                    .into_iter()
                    .collect(),
                ..NewFact::about(short.clone(), "paid at the counter", date(2026, 4, 18))
            }),
        )
        .await;
    }
    let found = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(short.clone()),
                ..graph::Selection::default()
            },
            include: graph::Include {
                facts: false,
                prose: false,
                stood_for: false,
                counted: false,
                status: None,
            },
            follow: None,
            history: Some(graph::History::of("cost")),
            masked: Default::default(),
        },
    )
    .await
    .expect("a handle is a selection")
    .objects;
    let history = found[0].history.as_ref().expect("the query named a key");
    assert_eq!((history.total, history.writes.len()), (3, 3));
    assert_eq!(
        history.elided(),
        0,
        "a history that fits leaves nothing out, and says so"
    );
}

/// 🚨 **A claim rewritten twice comes back field-for-field identical to one
/// written once, unless a walk that read facts also says how many writes
/// stand behind each of them.**
///
/// Paired with a claim nobody corrected: the once-written claim's count is
/// the case that fails on a build where every claim reads as "revised".
pub async fn a_read_of_facts_says_how_many_times_each_was_written<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-revision-count");
    let once = capture(
        store,
        NewFact::about(subject.clone(), "never touched again", date(2026, 4, 18)),
    )
    .await;
    let corrected = capture(
        store,
        NewFact::about(subject.clone(), "lent to Ralph", date(2026, 4, 18)),
    )
    .await;
    edit(
        store,
        &corrected.address(),
        FactPatch {
            content: Some("Ralph gave it back".into()),
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;

    let found = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(subject.clone()),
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
    .objects;

    let revisions = &found[0].fact_revisions;
    assert_eq!(
        revisions.get(&once.id),
        Some(&1),
        "a claim nobody corrected has one write: {revisions:?}"
    );
    assert_eq!(
        revisions.get(&corrected.id),
        Some(&2),
        "the corrected claim carries the count that says so: {revisions:?}"
    );
}

/// **No flag of its own.** A walk that never asked for facts has none on
/// its object either, so there is nothing to count — the signal follows
/// `include.facts` rather than asking a caller to name it twice, which
/// would be the extra argument rule 155 exists to refuse.
pub async fn a_walk_with_no_facts_carries_no_revision_counts<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-no-facts-no-counts");
    capture(
        store,
        NewFact::about(subject.clone(), "said once", date(2026, 4, 18)),
    )
    .await;

    let found = graph::walk(
        &crate::memory::testing::reads_of(store),
        &[],
        &graph::GraphQuery {
            select: graph::Selection {
                subject: Some(subject.clone()),
                ..graph::Selection::default()
            },
            include: graph::Include {
                facts: false,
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
    .objects;

    assert!(
        found[0].fact_revisions.is_empty(),
        "a walk that did not ask for facts carries no revision counts either: {:?}",
        found[0].fact_revisions
    );
}

/// TEMPORARY(9.3.6) kept witness: Forwarding witness: claim_histories on every layer.
/// 🚨 **The batched read of a whole entity's history agrees with the
/// per-record read, fact for fact.**
///
/// One entity holding a claim nobody corrected and one corrected once —
/// the same pairing the per-fact case above uses, so a build that only
/// gets the single-write case right cannot pass both.
pub async fn claim_histories_agrees_with_claim_history_per_fact<M: Memory>(store: &M) {
    let subject = EntityId::person("person:contract-claim-histories");
    let once = capture(
        store,
        NewFact::about(subject.clone(), "said once", date(2026, 4, 18)),
    )
    .await;
    let corrected = capture(
        store,
        NewFact::about(subject.clone(), "lent to ralph", date(2026, 4, 18)),
    )
    .await;
    edit(
        store,
        &corrected.address(),
        FactPatch {
            content: Some("ralph gave it back".into()),
            provenance: Some(Provenance::Inference),
            ..Default::default()
        },
    )
    .await;

    let batched = store
        .claim_histories(&subject)
        .await
        .expect("claim_histories should succeed");
    assert_eq!(
        batched.len(),
        2,
        "one entry per fact on the entity: {batched:?}"
    );

    let words_of = |id: &FactId| -> Vec<String> {
        batched
            .get(id)
            .unwrap_or_else(|| panic!("{id:?} missing from the batched result: {batched:?}"))
            .iter()
            .map(|w| w.content.clone())
            .collect()
    };
    assert_eq!(words_of(&once.id), vec!["said once".to_string()]);
    assert_eq!(
        words_of(&corrected.id),
        vec![
            "lent to ralph".to_string(),
            "ralph gave it back".to_string()
        ],
        "oldest first, agreeing with claim_history's own order",
    );

    // **The negative that gives it meaning.** An entity nobody wrote is a
    // miss, exactly as claim_history and recall answer one — not an empty
    // map, which would read as "written and holding nothing".
    let ghost = EntityId::person("person:contract-claim-histories-ghost");
    let missing = store.claim_histories(&ghost).await;
    assert!(
        matches!(missing, Err(MemoryError::UnknownEntity { .. })),
        "an entity nobody created is a miss, not an empty history: {missing:?}"
    );
}

/// about the store rather than about the enum, and only a store can answer
/// it. The negative is the filter: a pet is not returned by a listing of
/// things, so the kind is carried rather than defaulted to something.
pub async fn a_pet_is_its_own_kind_in_the_store<M: Memory>(store: &M) {
    let cat = EntityId("pet:contract-pet-cat".into());
    ensure(store, &cat).await;

    let read = store
        .list_entities(Some(EntityKind::PET))
        .await
        .expect("a listing of pets");
    let found = read
        .iter()
        .find(|e| e.id == cat)
        .expect("the pet comes back from a listing of its own kind");
    assert_eq!(
        found.kind,
        EntityKind::PET,
        "and it reads back as a pet rather than as whatever a store defaults to: {found:?}",
    );

    let things = store
        .list_entities(Some(EntityKind::THING))
        .await
        .expect("a listing of things");
    assert!(
        !things.iter().any(|e| e.id == cat),
        "a pet is not a thing, and the store's own filter agrees: {things:?}",
    );
}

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
pub async fn a_rhythm_is_refused_without_a_parent<M: Memory>(store: &M) {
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
pub async fn a_rhythm_holding_advances_from_and_no_cadence_is_refused<M: Memory>(store: &M) {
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
pub async fn a_rule_that_cannot_recur_from_the_loops_own_day_is_refused<M: Memory>(store: &M) {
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
pub async fn a_write_that_moves_only_the_day_a_rule_runs_from_is_judged_against_the_stored_rule<
    M: Memory,
>(
    store: &M,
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
pub async fn a_snooze_day_holds_the_loop_back_only_while_the_snooze_is_the_last_check_in<
    M: Memory,
>(
    store: &M,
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

/// **A kind the software starts shipping lands on a caller's own type of that
/// name without stopping the boot, and what the caller declared is
/// remembered.** The seed runs on every start, and a refusal here leaves the
/// process with no kinds loaded, so an instance that declared a type under a
/// name a later build ships as a kind would come up unable to resolve a
/// handle. The kind's keys replace the type's, exactly as a shipped type's
/// replace a caller's, and the refusal a caller's redeclaration meets names
/// what was displaced.
///
/// **Paired**: a caller's kind is still refused over a type of that name, so
/// this is the software's write alone and not a loosened rule.
pub async fn a_kind_the_software_ships_lands_on_a_callers_type_of_that_name<M: Memory>(store: &M) {
    let name = "contract-promise-like";
    let theirs = DeclaredType::new(name, vec![Field::new("promised_for", ValueType::Date)]);
    declare(store, theirs.clone()).await;

    // The caller's own kind over the caller's own type stays refused.
    let refused = store
        .declare_kind(
            name,
            Origin::Declared,
            vec![Field::required("promised_by", ValueType::Date)],
        )
        .await;
    assert!(
        matches!(refused, Err(MemoryError::InvalidEntity(_))),
        "a caller's kind does not replace a caller's type: {refused:?}"
    );

    // The software's write lands.
    store
        .declare_kind(
            name,
            Origin::Shipped,
            vec![Field::required("promised_by", ValueType::Date)],
        )
        .await
        .expect("a shipped kind must land where a caller's type holds the name");
    let displaced = store
        .displaced_type(name)
        .await
        .expect("the read answers")
        .unwrap_or_else(|| panic!("what the caller's type held was not remembered"));
    assert_eq!(
        displaced.fields, theirs.fields,
        "the keys the caller's declaration named, exactly as declared"
    );
    store
        .reclaim_kind(name)
        .await
        .expect("the contract's own kind is taken back");
}

/// **A promise is refused without a parent and, once it holds its day, may not
/// lose it.** The parent says whose job it is to keep; the day is the one key
/// the owed read needs, so a write that took it off would quietly stop the
/// promise being owed.
///
/// Both halves, paired with the write that lands: the same promise with a
/// parent is written, and the same edit that is refused for the day lands for
/// a key that is not required.
pub async fn a_promise_is_refused_without_a_parent_and_keeps_its_day<M: Memory>(store: &M) {
    // The promise kind's required day is a key the store holds once the kinds
    // are seeded, which a store's boot does and this case may not assume.
    crate::memory::kinds::seed(store)
        .await
        .expect("the kinds are seeded");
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

/// TEMPORARY(9.3.5) kept witness: W per backend: NothingToMerge.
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
pub async fn folding_a_duplicate_makes_the_split_answer_whole<M: Memory>(store: &M) {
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
pub async fn a_walk_from_a_folded_handle_says_where_it_went<M: Memory>(store: &M) {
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
pub async fn a_fold_names_the_duplicates_names_on_the_survivor_and_moves_none<M: Memory>(
    store: &M,
) {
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
pub async fn a_stale_address_after_a_fold_says_where_it_went<M: Memory>(store: &M) {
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
pub async fn a_fold_carries_the_lineage_that_points_at_what_it_moved<M: Memory>(store: &M) {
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
pub async fn a_survivor_renamed_after_a_fold_is_not_a_near_miss_of_its_folded_side<M: Memory>(
    store: &M,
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
pub async fn a_fold_repoints_a_pointer_wearing_a_former_handle_of_the_folded_side<M: Memory>(
    store: &M,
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
async fn held_and_walked<M: Memory>(
    store: &M,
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
pub async fn a_fold_repoints_a_reference_field_naming_the_folded_side<M: Memory>(store: &M) {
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
pub async fn a_fold_repoints_a_list_of_references_and_names_the_survivor_once<M: Memory>(
    store: &M,
) {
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

/// TEMPORARY(9.3.4) kept witness: W per door: session-kind gate on add.
/// **A session-kind handle is refused by `add_entity`, never written.**
///
/// `validate_write_subject` already refuses a memory write onto a session's
/// handle at six other call sites — this is the seventh, and the one that
/// stops the row from existing in the first place. Without it, a session-kind
/// entity `add_entity` creates is permanently inert the moment it lands: every
/// gated verb refuses to touch it again, and it is indistinguishable in the
/// store from a genuine session except by trying to write to it.
pub async fn add_entity_refuses_a_session_kind_handle<M: Memory>(store: &M) {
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

/// TEMPORARY(9.3.4) kept witness: W per door: usage-kind gate on add.
/// **A usage handle is refused by `add_entity`, never written.**
///
/// A week of usage is computed from run history at the read and held in no
/// store, so a stored row at its handle would shadow nothing and could never be
/// changed. The refusal names the read.
pub async fn add_entity_refuses_a_usage_kind_handle<M: Memory>(store: &M) {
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

/// TEMPORARY(9.3.5) kept witness: W per side: session-kind gate on merge.
/// **A session-kind handle is refused on either side of a merge.**
///
/// `merge` moves rows directly rather than through `capture`, so it never
/// passed through the gate the other six call sites share. The check runs
/// before either side's existence is resolved — a fold naming a session is
/// wrong by its kind alone, whether or not a row for that handle exists.
pub async fn merge_refuses_a_session_kind_handle_on_either_side<M: Memory>(store: &M) {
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
pub async fn a_merge_that_would_overfill_a_room_or_a_body_cap_is_refused<M: Memory>(store: &M) {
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
pub async fn a_rewrite_of_testimony_belongs_to_the_session_that_wrote_it<M: Memory>(store: &M) {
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
pub async fn a_resend_of_a_handle_valued_field_on_another_sessions_testimony_is_not_a_rewrite<
    M: Memory,
>(
    store: &M,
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
pub async fn a_testimony_claims_value_fields_belong_to_the_session_that_wrote_it<M: Memory>(
    store: &M,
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

/// TEMPORARY(9.3.4) kept witness: W per backend: key-before-rewrite precedence.
/// **A caller who may not write a ceiling key is told so before it is told to
/// archive and capture.** The route a testimony refusal names ends at the key's
/// own refusal for such a caller, so the key answers first. A caller who may
/// write the key still meets the testimony refusal, and so does a caller who
/// edits a value key: each refusal sits beside the one it is not.
pub async fn a_ceiling_key_on_another_sessions_testimony_gets_the_key_refusal<M: Memory>(
    store: &M,
) {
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

/// TEMPORARY(9.3.6) kept witness: Forwarding witness: add_entity_with_first_claim trait default.
/// **A thing created with its first claim is made whole or not at all.**
///
/// Three halves, each against the others. The call that is allowed makes the
/// thing and writes the claim with its fields. A first claim whose field breaks
/// the kind's own rule refuses the whole call and leaves no thing behind. A
/// first claim whose field links to a handle nobody holds is blocked and leaves
/// no thing behind either. Without the last two this case passes on a store
/// that creates first and captures after, and leaves an empty thing whenever
/// the second step refuses.
pub async fn an_entity_created_with_a_first_claim_is_made_whole_or_not_at_all<M: Memory>(
    store: &M,
) {
    // The kinds' keys, or a reference key holding no handle is a key nobody declared.
    crate::memory::kinds::seed(store)
        .await
        .expect("the kinds are seeded");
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

/// TEMPORARY(9.3.6) kept witness: Forwarding witness: own_fields_stay_* keys kept off the thing.
/// **Once own fields stay, a key sent as one stays on its record, and a setting
/// and a key jojobot computed reach the thing.** Not part of the contract list,
/// which runs on a store as it is: this is run on a store built so own fields
/// stay, in the fake and in the real store, until the change is the default.
pub async fn own_fields_stay_while_settings_and_computed_keys_reach<M: Memory>(store: &M) {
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

/// TEMPORARY(9.3.6) kept witness: W: old-mode door (contract).
/// **On a store from before own fields stayed, a key sent as an own field
/// reaches its thing, and an edit of it goes on reaching.** The pair of
/// [`own_fields_stay_while_settings_and_computed_keys_reach`]: not part of the
/// contract list, which runs on a store as it is, and run on a store built in the
/// old mode in the fake and in the real store, so both answer for the mode.
pub async fn own_fields_reach_their_thing_on_a_store_from_before_the_change<M: Memory>(store: &M) {
    let thing = EntityId("thing:contract-reaches".into());
    add(
        store,
        NewEntity::new(thing.clone(), "Contract Reaches", "contract-fixture"),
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
            session: Some("session-reaches".to_string()),
            ..NewFact::about(thing.clone(), "three keys, three ways", date(2026, 9, 1))
        },
    )
    .await;
    let held = store.fields(&thing).await.expect("fields read");
    assert_eq!(held["own_key"], "o", "an own field reaches its thing");
    assert_eq!(held["set_key"], "s", "a setting reaches the thing");
    assert_eq!(
        held["computed_key"], "c",
        "a key jojobot computed reaches the thing"
    );

    // **An edit of the own field goes on reaching**, so correcting a claim
    // corrects the thing, and so does a new own field the edit adds.
    store
        .update_fact(
            &claim.address(),
            FactPatch {
                fields: pairs(&[("own_key", "o2"), ("late_key", "l")]),
                session: Some("session-reaches".to_string()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("the patch lands")
        .written()
        .expect("nothing blocks it");
    let held = store.fields(&thing).await.expect("fields read");
    assert_eq!(held["own_key"], "o2", "the rewritten own field reached");
    assert_eq!(
        held["late_key"], "l",
        "an own field first written by an edit reaches too"
    );

    assert!(
        store
            .keys_kept_off_the_thing(&claim.address())
            .await
            .expect("the record's classes read")
            .is_empty(),
        "no key of the record is held off the thing",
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
pub async fn a_setting_bag_reaches_the_thing_and_a_key_stays_in_its_bag<M: Memory>(store: &M) {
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
pub async fn a_write_answers_with_the_bags_a_read_of_the_claim_serves<M: Memory>(store: &M) {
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

/// TEMPORARY(9.3.6) kept witness: Forwarding witness: update_entity_with_claim trait default.
/// **An entity is edited and a claim sets keys on it in one act, made whole or
/// not at all.**
///
/// Three halves, each against the others. The call that is allowed edits the
/// thing and writes the claim, whose keys are the thing's settings. An edit that
/// the entity screen blocks writes no claim. A claim that a guard blocks takes
/// the edit back with it, so a name is never changed under a refused claim; that
/// is the half a store that edits first and captures after fails.
pub async fn an_entity_edited_with_a_claim_is_made_whole_or_not_at_all<M: Memory>(store: &M) {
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
pub async fn a_move_of_a_document_section_is_layout_and_its_words_stay_protected<M: Memory>(
    store: &M,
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
pub async fn a_document_split_into_sections_joins_back_to_the_bytes_put<M: Memory>(store: &M) {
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
pub async fn a_rewrite_of_testimony_details_belongs_to_the_session_that_wrote_it<M: Memory>(
    store: &M,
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

/// **Every case of the memory contract, listed once.** The list is a macro so
/// that counting the cases and running a slice of them read the same list: a
/// case added here is counted and run, and no second list can drift from it.
/// `$m` is called once per case, with the case's call as its argument; `$store`
/// is the store the case is run against.
macro_rules! all_cases {
    ($m:ident, $store:ident) => {
        $m!(the_write_summary_of_a_store_with_no_writes_answers_and_names_no_moment($store));
        $m!(capture_reads_back($store));
        $m!(preserves_all_fields($store));
        $m!(a_claim_can_say_nothing_about_when_the_thing_happened($store));
        $m!(a_claims_span_covers_every_day_it_ran($store));
        $m!(happened_through_with_no_start_is_refused($store));
        $m!(a_patch_may_widen_a_standing_start_but_not_orphan_one($store));
        $m!(the_day_a_thing_happened_is_versioned_like_the_rest_of_the_claim($store));
        $m!(derived_from_must_name_a_fact_that_exists($store));
        $m!(derived_from_on_an_edit_must_name_a_fact_that_exists($store));
        $m!(pipe_in_content_round_trips($store));
        $m!(a_backslash_in_content_round_trips($store));
        $m!(details_hold_paragraph_breaks_and_round_trip($store));
        $m!(a_document_split_into_sections_joins_back_to_the_bytes_put($store));
        $m!(a_move_of_a_document_section_is_layout_and_its_words_stay_protected($store));
        $m!(both_provenances_survive($store));
        $m!(a_content_replacement_without_provenance_is_refused($store));
        $m!(a_rewrite_of_testimony_belongs_to_the_session_that_wrote_it($store));
        $m!(a_rewrite_of_testimony_details_belongs_to_the_session_that_wrote_it($store));
        $m!(a_testimony_claims_value_fields_belong_to_the_session_that_wrote_it($store));
        $m!(a_resend_of_a_handle_valued_field_on_another_sessions_testimony_is_not_a_rewrite($store));
        $m!(a_ceiling_key_on_another_sessions_testimony_gets_the_key_refusal($store));
        $m!(a_setting_bag_reaches_the_thing_and_a_key_stays_in_its_bag($store));
        $m!(a_key_that_stays_on_its_record_is_in_the_trails_with_its_moment($store));
        $m!(a_write_answers_with_the_bags_a_read_of_the_claim_serves($store));
        $m!(an_entity_edited_with_a_claim_is_made_whole_or_not_at_all($store));
        $m!(edge_whitespace_is_normalized($store));
        $m!(multiple_facts_all_recallable($store));
        $m!(subjects_are_isolated($store));
        $m!(malicious_subjects_are_rejected($store));
        $m!(recall_unknown_is_a_miss_not_an_empty_page($store));

        $m!(every_kind_holds_facts($store));

        $m!(a_claim_carries_when_it_was_taken_in($store));
        $m!(folding_a_duplicate_makes_the_split_answer_whole($store));
        $m!(a_fold_carries_the_lineage_that_points_at_what_it_moved($store));
        $m!(a_fold_names_the_duplicates_names_on_the_survivor_and_moves_none($store));
        $m!(a_fold_repoints_a_pointer_wearing_a_former_handle_of_the_folded_side($store));
        $m!(a_survivor_renamed_after_a_fold_is_not_a_near_miss_of_its_folded_side($store));
        $m!(a_fold_repoints_a_reference_field_naming_the_folded_side($store));
        $m!(a_fold_repoints_a_list_of_references_and_names_the_survivor_once($store));
        $m!(a_walk_from_a_folded_handle_says_where_it_went($store));
        $m!(a_merge_reads_back_as_an_event_with_its_session_and_the_claim_map($store));
        $m!(two_documents_merged_leave_one_document_holding_both_in_order($store));
        $m!(two_lists_merged_keep_each_lists_order($store));
        $m!(a_merged_lists_ticks_follow_their_entries($store));
        $m!(a_chain_of_three_document_merges_serves_each_section_once_in_order($store));
        $m!(a_merge_of_a_document_and_a_thing_is_refused_with_the_route($store));
        $m!(a_merge_judges_each_side_in_turn_so_an_already_folded_side_is_refused_before_a_missing_one($store));
        $m!(a_parent_cannot_be_folded_into_its_own_descendant($store));
        $m!(a_folded_row_takes_neither_prose_nor_an_edit($store));
        $m!(a_fold_that_earns_two_refusals_is_refused_for_the_first_guard($store));
        $m!(an_address_from_before_a_merge_still_names_its_claim($store));
        $m!(an_address_from_before_a_chain_of_merges_names_its_claim_at_the_end($store));
        $m!(what_was_built_on_a_folded_claim_is_found_from_every_address_it_has_had($store));
        $m!(a_bot_that_reported_to_a_folded_bot_reports_to_the_survivor($store));
        $m!(a_receipt_of_a_survivor_names_the_folded_names_the_roster_shows($store));
        $m!(the_folded_names_of_a_survivor_come_in_the_order_of_the_handles($store));
        $m!(merged_testimony_is_rewritten_only_by_the_session_that_made_it($store));
        $m!(a_key_only_the_folded_thing_wrote_has_a_trail_on_the_survivor($store));
        $m!(a_claims_lineage_is_walkable_from_its_source($store));
        $m!(a_folded_value_says_who_backs_it($store));
        $m!(a_summed_key_has_no_backing_to_report($store));
        $m!(a_machine_read_claim_names_what_it_was_read_from($store));
        $m!(referring_to_answers_from_the_far_end($store));
        $m!(referring_to_follows_a_declared_reference_key($store));
        $m!(referring_to_finds_a_reference_to_a_renamed_target($store));
        $m!(a_merge_into_the_callers_own_bot_cannot_carry_a_ceiling_onto_it($store));
        $m!(the_chart_is_judged_against_the_chain_read_inside_the_write($store));
        $m!(a_merge_cannot_fold_a_bot_into_one_that_sits_below_it($store));
        $m!(the_head_of_a_chart_places_itself($store));
        $m!(a_bot_requests_spec_is_judged_by_the_chain_above_its_target($store));
        $m!(a_bot_request_is_not_folded_into_another_thing($store));
        $m!(a_merge_judges_a_guarded_key_its_duplicate_set_and_cleared($store));
        $m!(a_first_target_is_judged_by_the_target_and_not_a_held_manager($store));
        $m!(a_retracted_generation_is_still_the_highest_ever_written($store));
        $m!(a_claim_that_sets_only_the_generation_is_not_taken_back($store));
        $m!(a_retraction_and_its_generation_claim_land_as_one_act($store));
        $m!(a_retraction_under_a_former_handle_carries_its_generation_claim($store));
        $m!(an_archive_and_its_generation_claim_land_as_one_act($store));
        $m!(a_merge_into_a_request_carries_its_generation($store));
        $m!(the_operator_is_named_by_any_bot_and_changed_only_by_the_head_of_the_chart($store));
        $m!(a_threads_ceiling_is_set_only_above_the_bots_that_write_into_it($store));
        $m!(a_threads_ageing_is_set_only_above_the_bots_that_write_into_it($store));
        $m!(thought_writers_are_the_bots_whose_claims_point_at_the_thread($store));
        $m!(a_bot_renamed_twice_still_reads_its_own_thought_as_its_own($store));
        $m!(a_bot_folded_into_another_reads_as_the_survivor_in_a_claims_history($store));
        $m!(a_nested_merge_keeps_a_foreign_thoughts_author_when_the_cap_is_judged($store));
        $m!(a_dropped_thought_is_archived_by_the_session_that_captured($store));
        $m!(a_record_filed_by_a_folded_bot_makes_its_survivor_a_writer($store));
        $m!(a_run_with_no_session_row_that_filled_a_thread_is_a_writer_of_it($store));
        $m!(a_record_setting_a_request_key_makes_its_filer_a_writer_of_the_thread($store));
        $m!(keys_holding_answers_each_leaf_as_a_filter_reads_it($store));
        $m!(keys_holding_finds_the_decisions_that_name_a_handle($store));
        $m!(a_retired_chain_of_decisions_reads_on_to_the_one_that_stands($store));
        $m!(two_replacers_are_chosen_by_standing_then_by_handle($store));
        $m!(ordered_first_k_places_things_by_value_and_never_cuts_a_tie($store));
        $m!(undoing_the_newest_manager_cannot_close_a_loop($store));
        $m!(restating_the_same_manager_is_not_a_change($store));
        $m!(a_thought_carrying_a_guarded_key_cannot_be_dropped_to_make_room($store));
        $m!(a_thought_carrying_a_request_word_is_dropped_to_make_room($store));
        $m!(a_manager_folded_into_another_keeps_its_reports_in_the_chain($store));
        $m!(referring_to_finds_a_target_named_in_a_list_of_references($store));
        $m!(a_work_items_status_lands_whatever_word_it_holds($store));
        crate::where_keys_cases!($m, $store);
        $m!(a_child_names_its_parent_and_reads_back($store));
        $m!(numbered_siblings_are_not_refused_for_their_names($store));
        $m!(a_dated_series_under_one_parent_is_not_a_near_miss($store));
        $m!(a_numbered_series_under_one_parent_is_not_a_near_miss($store));
        $m!(children_are_handles_and_one_level_deep($store));
        $m!(a_write_that_rewrites_a_child_leaves_it_where_it_was($store));
        $m!(a_parent_that_is_not_a_handle_is_refused_before_the_guard($store));
        $m!(children_of_an_unknown_entity_is_a_miss($store));
        $m!(an_unnamed_parent_is_refused_and_provisions_nothing($store));
        $m!(nothing_may_be_its_own_parent($store));
        $m!(prose_is_replaced_whole_and_reads_back($store));
        $m!(a_blank_day_on_a_promise_is_refused_like_a_clear($store));
        $m!(add_entity_reads_back($store));
        $m!(list_entities_filters_by_kind($store));
        $m!(update_entity_edits_metadata_in_place($store));
        $m!(update_entity_screens_a_colliding_rename($store));
        $m!(update_entity_screens_a_colliding_alias($store));
        $m!(update_entity_is_not_blocked_by_its_own_labels($store));
        $m!(update_entity_does_not_re_screen_the_handle($store));
        $m!(a_creation_refused_on_the_name_alone_needs_a_reason_beside_the_token($store));
        $m!(a_rename_and_a_relabel_refused_on_the_name_alone_need_a_reason_beside_the_token($store));
        $m!(update_entity_without_a_rename_is_not_screened($store));
        $m!(update_entity_unknown_handle_never_creates($store));
        $m!(a_second_rename_of_a_stale_handle_reports_where_it_went($store));
        $m!(add_entity_keeps_its_alternate_names($store));
        $m!(add_entity_screens_every_name_an_entity_answers_to($store));
        $m!(rules_index_counts_only_rules($store));
        $m!(rules_index_preserves_authored_settings($store));
        $m!(capture_writes_an_edge_that_reads_back($store));
        $m!(reading_a_bots_thoughts_never_touches_their_history($store));
        $m!(field_ages_say_when_each_key_was_taken_in_and_when_anything_was($store));
        $m!(a_bookkeeping_write_is_no_change_of_the_thing($store));
        $m!(a_creation_writes_the_records_beside_its_first_claim_in_one_act($store));
        $m!(a_thought_pointing_at_a_thread_is_in_the_room($store));
        $m!(a_room_fulls_subject_is_never_a_bare_badge($store));
        $m!(a_bots_room_enforces_its_capacity($store));
        $m!(a_refused_capture_does_not_drop_the_thought_it_named($store));
        $m!(a_full_rooms_refusal_serves_each_thought_whole($store));
        $m!(a_claim_made_after_a_merge_gets_an_id_nobody_holds($store));
        $m!(a_capture_with_a_reserved_key_and_an_empty_receipt_is_told_the_key($store));
        $m!(the_ceiling_guard_reads_the_fold_across_every_edit_and_retract_path($store));
        $m!(update_fact_drawing_a_connection_edge_into_a_full_room_is_refused($store));
        $m!(a_thoughts_body_is_capped_at_its_containers_own_value_or_the_default($store));
        $m!(the_default_body_cap_binds_only_a_thing_that_carries_a_capacity($store));
        $m!(a_thoughts_details_count_against_its_body_cap($store));
        $m!(
            update_fact_over_the_body_cap_is_refused_on_content_and_on_the_edge_that_makes_it_a_thought(
                $store
            )
        );
        $m!(a_thing_cannot_set_its_own_thought_body_cap_either($store));
        $m!(an_edit_that_leaves_an_over_cap_thoughts_content_untouched_still_lands($store));
        $m!(an_edit_to_a_thought_already_in_an_over_capacity_room_still_lands($store));
        $m!(an_uncapped_thing_is_refused_nothing($store));
        $m!(a_non_bots_room_enforces_its_capacity_too($store));
        $m!(a_borrow_crosses_the_ceiling_exactly_once($store));
        $m!(an_aged_thought_frees_the_room($store));
        $m!(an_edit_into_a_room_counts_it_the_way_a_capture_does($store));
        $m!(touching_an_aged_thought_into_a_full_room_is_refused($store));
        $m!(an_archived_thought_frees_its_slot($store));
        $m!(a_dropped_thoughts_edge_survives_the_pointers_own_rename($store));
        $m!(every_edge_shape_reads_back($store));
        $m!(a_wrong_kind_edge_object_is_refused($store));
        $m!(an_edge_object_is_screened_by_the_guard($store));
        $m!(update_fact_attaches_an_edge($store));
        $m!(update_fact_sets_and_clears_a_field($store));

        $m!(a_key_written_many_times_holds_one_value_and_counts($store));
        $m!(a_counter_totals_its_writes_and_keeps_them($store));
        $m!(an_edit_appends_and_the_value_it_replaced_stays_in_the_history($store));
        $m!(clearing_a_key_leaves_its_writes_behind($store));
        $m!(history_of_an_unwritten_key_is_empty_and_of_no_entity_is_a_miss($store));
        $m!(a_correction_keeps_what_the_claim_used_to_say($store));
        $m!(claim_history_of_no_record_is_a_miss_and_of_no_entity_is_an_entity_miss($store));
        $m!(each_write_of_a_claim_records_its_own_moment($store));

        $m!(a_records_fields_survive_capture($store));
        $m!(a_records_ref_is_screened_by_the_guard($store));
        $m!(a_reserved_field_key_is_refused($store));
        $m!(retracting_a_record_marks_it_and_records_why($store));
        $m!(a_retraction_is_one_way($store));
        $m!(the_retraction_marker_is_not_one_of_the_things_fields($store));
        $m!(clearing_the_retraction_marker_is_refused($store));
        $m!(a_retraction_needs_no_reason($store));
        $m!(retracting_an_unknown_address_never_writes($store));

        $m!(facts_carry_a_usable_address($store));
        $m!(update_fact_edits_in_place($store));
        $m!(an_edit_against_a_stale_revision_is_refused_and_writes_nothing($store));
        $m!(a_text_edit_lands_on_the_text_it_read_and_is_refused_when_the_claim_moved($store));
        $m!(a_store_refuses_a_text_edit_nothing_applied($store));
        $m!(an_edit_can_carry_a_new_day_and_omitted_leaves_it_alone($store));
        $m!(a_refutation_is_an_ordinary_content_edit($store));
        $m!(promotion_to_testimony_needs_confirmation($store));
        $m!(demotion_to_inference_is_free($store));

        $m!(a_hedged_claim_round_trips($store));
        $m!(standing_defaults_to_what_the_provenance_implies($store));
        $m!(a_capture_declares_its_own_standing($store));
        $m!(settling_a_hedge_needs_confirmation_and_keeps_its_provenance($store));
        $m!(reopening_a_settled_claim_needs_no_ceremony($store));
        $m!(a_patch_moves_only_the_axis_it_names($store));
        $m!(update_fact_unknown_address_never_creates($store));
        $m!(update_fact_tells_an_unknown_handle_from_an_empty_entity($store));

        $m!(capture_requires_an_existing_subject($store));
        $m!(capture_requires_an_existing_edge_object($store));
        $m!(update_fact_requires_an_existing_edge_object($store));
        $m!(a_rename_and_a_recreated_handle_does_not_hijack_an_edge($store));
        $m!(a_rename_and_a_recreated_handle_does_not_hijack_a_ref($store));
        $m!(a_rename_and_a_recreated_handle_does_not_hijack_a_parent($store));
        $m!(a_same_handle_rename_with_a_different_parent_reparents($store));
        $m!(a_same_handle_rename_naming_no_real_change_is_still_refused($store));
        $m!(a_same_handle_rename_naming_an_unknown_parent_is_blocked($store));
        $m!(malformed_entity_fields_are_rejected($store));
        $m!(a_cross_link_takes_the_task_layers_own_grammar($store));
        $m!(a_field_at_the_validators_limit_survives_storage($store));

        $m!(a_declared_type_reads_back($store));
        $m!(the_type_roster_is_ordered_by_name($store));
        $m!(declaring_a_type_again_replaces_its_keys($store));
        $m!(a_type_with_no_keys_is_refused_and_writes_nothing($store));
        $m!(a_shipped_type_refuses_a_callers_redeclaration($store));
        $m!(a_shipped_write_displacing_a_callers_type_is_remembered($store));
        $m!(a_shipped_type_declared_fresh_displaces_nothing($store));
        $m!(two_stored_types_may_name_one_key($store));
        $m!(a_stored_type_matches_a_record_that_never_declared_it($store));

        $m!(a_graph_query_selects_a_kind_and_returns_its_prose($store));
        $m!(a_graph_query_filters_on_a_stored_value_and_walks_an_edge($store));
        $m!(a_walk_marks_a_link_whose_claim_the_store_took_back($store));
        $m!(a_documents_id_is_not_the_handle_and_survives_a_rewrite($store));
        $m!(a_value_is_found_without_naming_the_key_it_is_under($store));
        $m!(a_rewrite_can_take_the_edge_off_and_leaves_it_alone_otherwise($store));
        $m!(an_edit_serves_refs_under_the_handles_they_answer_to($store));
        $m!(a_declared_reference_key_is_walkable_against_the_store($store));
        $m!(a_relation_walk_reads_what_a_thing_holds_now($store));
        $m!(a_trip_records_who_came_and_answers_from_either_end($store));
        $m!(the_kinds_are_rows_and_a_shipped_one_is_closed($store));
        $m!(an_owned_kind_this_build_dropped_is_reclaimed($store));
        $m!(a_kind_declaration_says_whether_it_changed_the_store($store));
        $m!(a_callers_keys_on_a_shipped_kind_survive_every_start($store));
        $m!(a_types_must_refuses_a_claim_that_does_not_meet_it($store));
        $m!(a_must_token_lifts_only_the_rule_it_names($store));
        $m!(a_must_relative_day_counts_from_the_callers_day($store));
        $m!(a_stored_must_refuses_no_write_while_it_is_switched_off($store));
        $m!(a_pet_is_its_own_kind_in_the_store($store));
        $m!(a_rhythm_is_refused_without_a_parent($store));
        $m!(a_rhythm_holding_advances_from_and_no_cadence_is_refused($store));
        $m!(a_rule_that_cannot_recur_from_the_loops_own_day_is_refused($store));
        $m!(a_write_that_moves_only_the_day_a_rule_runs_from_is_judged_against_the_stored_rule($store));
        $m!(a_rule_no_day_satisfies_is_refused_with_a_day_only_when_the_loop_has_one($store));
        $m!(a_promise_is_refused_without_a_parent_and_keeps_its_day($store));
        $m!(a_kind_the_software_ships_lands_on_a_callers_type_of_that_name($store));
        $m!(a_snooze_day_holds_the_loop_back_only_while_the_snooze_is_the_last_check_in($store));
        $m!(a_bots_own_boot_seats_are_not_its_own_to_set($store));
        $m!(a_thing_reads_back_as_its_fields_folded($store));
        $m!(a_filter_tree_gives_the_same_answer_from_every_store($store));
        $m!(the_newest_write_wins_however_old_the_record_it_landed_in($store));
        $m!(a_cleared_key_is_not_resurrected_by_an_older_record($store));
        $m!(clearing_a_key_the_record_never_carried_changes_nothing($store));
        $m!(a_reference_keeps_the_kind_it_points_at($store));
        $m!(a_write_cannot_put_a_value_the_type_refuses($store));
        $m!(a_type_named_after_a_kind_does_not_gate_that_kinds_writes($store));
        $m!(neither_half_writes_over_the_others_keys($store));
        $m!(a_closed_set_refuses_a_write_outside_it($store));
        $m!(a_reference_must_name_an_entity_that_exists($store));
        $m!(a_field_naming_nothing_is_refused_under_any_key($store));
        $m!(a_handle_under_an_undeclared_key_follows_a_rename($store));
        $m!(an_archived_entity_is_restored_and_nothing_else_moves($store));
        $m!(a_write_cannot_break_a_fit_that_already_exists($store));
        $m!(a_supersede_that_breaks_a_fit_is_refused_and_a_retraction_is_not($store));
        $m!(a_walk_flags_a_link_drawn_by_a_claim_archived_through_an_ordinary_edit($store));
        $m!(a_declared_type_with_no_must_governs_no_write($store));
        $m!(a_long_history_is_cut_to_its_newest_and_says_how_many($store));
        $m!(a_read_of_facts_says_how_many_times_each_was_written($store));
        $m!(an_entity_created_with_a_first_claim_is_made_whole_or_not_at_all($store));
        $m!(a_walk_with_no_facts_carries_no_revision_counts($store));
        $m!(claim_histories_agrees_with_claim_history_per_fact($store));

        $m!(archive_entity_persists_the_reason_and_the_moment($store));
        $m!(an_entity_history_returns_each_earlier_value_in_order_naming_its_session(
            $store
        ));
        $m!(a_merge_is_in_the_history_of_the_survivor_and_of_the_children_it_moved($store));
        $m!(a_second_archive_is_refused_not_overwritten($store));

        $m!(add_entity_refuses_a_session_kind_handle($store));
        $m!(add_entity_refuses_a_usage_kind_handle($store));
        $m!(merge_refuses_a_session_kind_handle_on_either_side($store));
        $m!(a_merge_that_would_overfill_a_room_or_a_body_cap_is_refused($store));
        $m!(a_retraction_and_a_merge_record_the_session_that_made_them($store));
        $m!(an_archive_with_a_reason_keeps_the_details_and_records_the_reason($store));
        $m!(a_claim_is_a_thought_of_its_home_by_one_test_on_a_bot_and_on_anything_else($store));
        $m!(a_claim_names_the_bot_that_wrote_it_whether_or_not_its_run_has_a_row($store));

    };
}

/// **A retraction and a fold record the session that made them.** Each writes
/// two claims, and each is written with the session the caller sent: the claim
/// taken back gains a write of its own, and the account the act leaves is a
/// first write. An ordinary capture names its session as it always did, which is
/// the positive the rest is read against.
pub async fn a_retraction_and_a_merge_record_the_session_that_made_them<M: Memory>(store: &M) {
    let thing = EntityId("topic:contract-acting-thing".into());
    let keep = EntityId("topic:contract-acting-keep".into());
    let dup = EntityId("topic:contract-acting-dup".into());
    for (id, name) in [(&thing, "Gravel Pit"), (&keep, "Orchard"), (&dup, "Meadow")] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let written = |writes: &[crate::memory::ClaimWrite]| -> Vec<Option<String>> {
        writes.iter().map(|write| write.session.clone()).collect()
    };
    let claimed = capture(
        store,
        NewFact {
            session: Some("run-first".into()),
            ..NewFact::about(thing.clone(), "the quarry opens at dawn", date(2026, 8, 1))
        },
    )
    .await;
    let control = store
        .claim_history(&claimed.address())
        .await
        .expect("the history of a captured claim");
    assert_eq!(
        written(&control),
        vec![Some("run-first".to_string())],
        "an ordinary capture names its session"
    );

    let taken_back = store
        .retract(
            &claimed.address(),
            Some("written in error"),
            date(2026, 8, 2),
            &other_caller(),
            Some("run-second"),
        )
        .await
        .expect("the retraction lands");
    let history = store
        .claim_history(&claimed.address())
        .await
        .expect("the history of a retracted claim");
    assert_eq!(
        written(&history),
        vec![
            Some("run-first".to_string()),
            Some("run-second".to_string())
        ],
        "the retraction is a write of the claim and names the run that made it"
    );
    let account = store
        .claim_history(&taken_back.record.address())
        .await
        .expect("the history of the account");
    assert_eq!(
        written(&account),
        vec![Some("run-second".to_string())],
        "the account of a retraction names the run that made it"
    );

    capture(
        store,
        NewFact::about(dup.clone(), "the meadow floods in spring", date(2026, 8, 1)),
    )
    .await;
    let folded = store
        .merge(
            &dup,
            &keep,
            Some("one orchard under two names"),
            date(2026, 8, 3),
            &other_caller(),
            Some("run-third"),
        )
        .await
        .expect("the fold lands");
    let account = store
        .claim_history(&folded.record.address())
        .await
        .expect("the history of the fold's account");
    assert_eq!(
        written(&account),
        vec![Some("run-third".to_string())],
        "the account of a fold names the run that made it"
    );

    let unnamed = capture(
        store,
        NewFact::about(thing.clone(), "the quarry closes at dusk", date(2026, 8, 4)),
    )
    .await;
    let taken = store
        .retract(
            &unnamed.address(),
            None,
            date(2026, 8, 5),
            &other_caller(),
            None,
        )
        .await
        .expect("a retraction with no run lands");
    let history = store
        .claim_history(&taken.record.address())
        .await
        .expect("the history");
    assert_eq!(written(&history), vec![None], "no run, no name invented");
}

/// TEMPORARY(9.3.6) kept witness: Forwarding witness: key_trails on every layer.
/// **A key that stays on its record is in the trails with the moment the store
/// took each write in, and a key that reaches the thing is in the history and
/// not here.** Paired in one claim: the setting reaches the thing, the own field
/// stays on the record, and an edit of the own field is a second write of it.
/// **Held on every layer**, because a layer that leaves the trails to the
/// trait's default answers from its own `history`, which leaves these out.
pub async fn a_key_that_stays_on_its_record_is_in_the_trails_with_its_moment<M: Memory>(store: &M) {
    let thing = EntityId("thing:contract-record-writes".into());
    add(
        store,
        NewEntity::new(thing.clone(), "Contract Record Writes", "contract-fixture"),
    )
    .await;
    let pairs = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let claim = capture(
        store,
        NewFact {
            fields: pairs(&[("own_key", "o1"), ("set_key", "s1")]),
            sets: ["set_key".to_string()].into_iter().collect(),
            session: Some("session-record-writes".to_string()),
            ..NewFact::about(thing.clone(), "one claim, two bags", date(2026, 9, 1))
        },
    )
    .await;
    store
        .update_fact(
            &claim.address(),
            FactPatch {
                fields: pairs(&[("own_key", "o2")]),
                session: Some("session-record-writes".to_string()),
                ..Default::default()
            },
            &other_caller(),
        )
        .await
        .expect("an edit of an own field lands");

    let trails = store.key_trails(&thing).await.expect("the trails read");
    let own: Vec<&crate::memory::RecordFieldWrite> = trails
        .record_writes
        .iter()
        .filter(|write| write.key == "own_key")
        .collect();
    assert_eq!(
        own.iter()
            .map(|write| write.value.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("o1"), Some("o2")],
        "both writes of the own field are here, oldest first: {:?}",
        trails.record_writes
    );
    assert_eq!(
        own.iter().map(|write| write.ordinal).collect::<Vec<_>>(),
        vec![1, 2],
        "each write has its place among the writes of the key, from one: {own:?}"
    );
    assert!(
        own.iter().all(|write| write.fact == claim.id),
        "each write names the record that carried it: {own:?}"
    );
    assert!(
        own.iter().all(|write| write.written_at.is_some()),
        "each write carries the moment the store took it in: {own:?}"
    );
    assert!(
        own[0].written_at <= own[1].written_at,
        "the second write is not before the first: {own:?}"
    );
    // The pair: what reaches the thing is in the history and not in these.
    assert!(
        trails
            .record_writes
            .iter()
            .all(|write| write.key != "set_key"),
        "a key that reaches the thing is not one that stays on its record: {:?}",
        trails.record_writes
    );
    assert!(
        trails.history.contains_key("set_key") && !trails.history.contains_key("own_key"),
        "the history holds the setting and leaves out the own field: {:?}",
        trails.history.keys().collect::<Vec<_>>()
    );
}

/// **An archive that carries a reason keeps the details the claim held and
/// records the reason in the record's own `archive_reason`.** Paired: an archive
/// that sends no details changes none, and details sent back as they stand are
/// no reason.
pub async fn an_archive_with_a_reason_keeps_the_details_and_records_the_reason<M: Memory>(
    store: &M,
) {
    use crate::memory::ARCHIVE_REASON;
    let subject = EntityId("thing:contract-archive-reason".into());
    add(
        store,
        NewEntity::new(
            subject.clone(),
            "Contract Archive Reason",
            "contract-fixture",
        ),
    )
    .await;
    let about = subject.clone();
    let claim = |content: &str| {
        let mut fact = NewFact::about(about.clone(), content, date(2026, 10, 1));
        fact.provenance = Provenance::Inference;
        fact.details = Some("Marge said it at the fair".into());
        fact
    };
    let read = |id: crate::memory::FactId| {
        let (store, subject) = (store, subject.clone());
        async move {
            store
                .recall(&subject)
                .await
                .expect("recall should succeed")
                .into_iter()
                .find(|f| f.id == id)
                .expect("the claim is read back")
        }
    };

    let reasoned = capture(store, claim("the picnic is off")).await;
    let archived = edit(
        store,
        &reasoned.address(),
        FactPatch {
            status: Some(FactStatus::Archived),
            details: Some("replaced by #f9".into()),
            ..FactPatch::default()
        },
    )
    .await;
    for held in [archived, read(reasoned.id.clone()).await] {
        assert_eq!(held.status, FactStatus::Archived);
        assert_eq!(held.details.as_deref(), Some("Marge said it at the fair"));
        assert_eq!(
            held.fields.get(ARCHIVE_REASON).map(String::as_str),
            Some("replaced by #f9")
        );
    }

    let bare = capture(store, claim("the picnic is on")).await;
    edit(
        store,
        &bare.address(),
        FactPatch {
            status: Some(FactStatus::Archived),
            ..FactPatch::default()
        },
    )
    .await;
    let held = read(bare.id.clone()).await;
    assert_eq!(held.details.as_deref(), Some("Marge said it at the fair"));
    assert!(
        !held.fields.contains_key(ARCHIVE_REASON),
        "{:?}",
        held.fields
    );

    let resent = capture(store, claim("the picnic moved")).await;
    edit(
        store,
        &resent.address(),
        FactPatch {
            status: Some(FactStatus::Archived),
            details: Some("Marge said it at the fair".into()),
            ..FactPatch::default()
        },
    )
    .await;
    let held = read(resent.id.clone()).await;
    assert!(
        !held.fields.contains_key(ARCHIVE_REASON),
        "{:?}",
        held.fields
    );
}

/// **Whether a connection claim is a thought of its home is one test, and a store
/// that is told who wrote the claim answers it the same way.** A cap a thing that
/// is not a bot set binds a bot's claim there; a cap a bot set on itself binds its
/// own claim and spares another bot's. Paired in one contract: each refusal sits
/// beside the claim that lands.
pub async fn a_claim_is_a_thought_of_its_home_by_one_test_on_a_bot_and_on_anything_else<
    M: Memory,
>(
    store: &M,
) {
    let person = EntityId("person:contract-authorship-home".into());
    let alpha = EntityId("bot:contract-authorship-alpha".into());
    let beta = EntityId("bot:contract-authorship-beta".into());
    let object = EntityId("thing:contract-authorship-object".into());
    for id in [&person, &alpha, &beta, &object] {
        ensure(store, id).await;
    }
    for home in [&person, &alpha] {
        capture(
            store,
            state(NewFact {
                fields: [(THOUGHT_BODY_CAP.to_string(), "5".to_string())]
                    .into_iter()
                    .collect(),
                ..NewFact::about(home.clone(), "cap is five", date(2026, 10, 6))
            }),
        )
        .await;
    }
    let claim = |home: &EntityId, writer: &EntityId, content: &str| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
        written_by_bot: Some(writer.clone()),
        ..NewFact::about(home.clone(), content, date(2026, 10, 7))
    };

    // A bot writing on a home that is not a bot is held to the home's cap.
    let refused = store
        .capture(claim(&person, &beta, "abcdef"))
        .await
        .expect_err("a cap set on a non-bot binds a bot's claim there");
    assert!(
        matches!(refused, MemoryError::ThoughtTooLong { cap: 5, .. }),
        "{refused:?}"
    );
    capture(store, claim(&person, &beta, "abcde")).await;

    // On a bot, the bot's own claim is held and another bot's is not.
    let refused = store
        .capture(claim(&alpha, &alpha, "abcdef"))
        .await
        .expect_err("a bot's own claim faces its cap");
    assert!(
        matches!(refused, MemoryError::ThoughtTooLong { cap: 5, .. }),
        "{refused:?}"
    );
    capture(store, claim(&alpha, &beta, "abcdefgh")).await;
}

/// **A claim carries the bot that wrote it, recorded at the write**, so a read
/// of the claim finds the author where the run behind it has no row. The claim
/// below names a run no row answers to: it reads as another bot's all the same,
/// and its first write names the bot. Paired with the home's own claim, which
/// reads as its own.
pub async fn a_claim_names_the_bot_that_wrote_it_whether_or_not_its_run_has_a_row<M: Memory>(
    store: &M,
) {
    let alpha = EntityId("bot:contract-writer-alpha".into());
    let beta = EntityId("bot:contract-writer-beta".into());
    let object = EntityId("thing:contract-writer-object".into());
    for id in [&alpha, &beta, &object] {
        ensure(store, id).await;
    }
    let claim = |writer: &EntityId, content: &str| NewFact {
        edge: Some(Edge::new(EdgeShape::Connection, object.clone())),
        written_by_bot: Some(writer.clone()),
        session: Some("no-such-run".to_string()),
        ..NewFact::about(alpha.clone(), content, date(2026, 10, 7))
    };
    let others = capture(store, claim(&beta, "the battery is flat")).await;
    let own = capture(store, claim(&alpha, "the fern needs water")).await;

    let read = store.recall(&alpha).await.expect("recall should succeed");
    let find = |id: &FactId| read.iter().find(|f| &f.id == id).expect("read back");
    assert!(
        find(&others.id).written_by_another,
        "another bot's claim reads as another's with no row behind its run"
    );
    assert!(
        !find(&own.id).written_by_another,
        "the home's own claim reads as its own"
    );
    let first = store
        .claim_history(&others.address())
        .await
        .expect("the history reads");
    assert_eq!(first[0].bot, Some(beta), "the first write names its bot");
}

/// **How many cases the memory contract lists.**
pub fn case_count() -> usize {
    let mut total = 0usize;
    macro_rules! counted {
        ($case:expr) => {
            total += 1;
        };
    }
    all_cases!(counted, nothing);
    total
}

/// **The cases of one part, as `from..to` positions in the list**: `of` parts
/// of `total` cases, each a run of neighbours and no two sharing one.
///
/// Neighbours stay together because a case may lean on a record a case near it
/// wrote. Every part runs on a store of its own, filled by its own cases only.
pub fn part_bounds(total: usize, part: usize, of: usize) -> (usize, usize) {
    (part * total / of, (part + 1) * total / of)
}

/// The whole contract on one store.
pub async fn run_all<M: Memory>(store: &M) {
    run_part(store, 0, 1).await;
}

/// **One part of the contract: `part` of `of`.** Run every part in `0..of` and
/// each case runs exactly once. The answer is how many cases this call ran, so
/// the parts' answers add up to [`case_count`].
pub async fn run_part<M: Memory>(store: &M, part: usize, of: usize) -> usize {
    let total = case_count();
    let (from, to) = part_bounds(total, part, of);
    let mut position = 0usize;
    let mut ran = 0usize;
    macro_rules! run {
        ($case:expr) => {
            if (from..to).contains(&position) {
                // Boxed, so each case's future lives on the heap: inlined, every
                // case's state shares this one future, and the largest overflows
                // a tokio worker's stack.
                Box::pin($case).await;
                ran += 1;
            }
            position += 1;
        };
    }
    all_cases!(run, store);
    assert_eq!(
        position, total,
        "the run walked a different list than it counted"
    );
    ran
}
