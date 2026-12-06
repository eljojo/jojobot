use super::base::{add_over_the_screen, read_back, read_entity, thing_fields};
use super::support::{add, capture, edit, ensure, other_caller, state, state_patch};
use super::*;
use crate::memory::{READ_FROM, READ_REF, THOUGHT_CAPACITY};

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
pub async fn a_claim_carries_when_it_was_taken_in(store: &LogMemory) {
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
pub async fn a_machine_read_claim_names_what_it_was_read_from(store: &LogMemory) {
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

pub async fn a_folded_value_says_who_backs_it(store: &LogMemory) {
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
pub async fn a_summed_key_has_no_backing_to_report(store: &LogMemory) {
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

pub async fn a_claims_lineage_is_walkable_from_its_source(store: &LogMemory) {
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

pub async fn referring_to_answers_from_the_far_end(store: &LogMemory) {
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
pub async fn referring_to_follows_a_declared_reference_key(store: &LogMemory) {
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
pub async fn referring_to_finds_a_reference_to_a_renamed_target(store: &LogMemory) {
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
pub async fn undoing_the_newest_manager_cannot_close_a_loop(store: &LogMemory) {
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
pub async fn a_manager_folded_into_another_keeps_its_reports_in_the_chain(store: &LogMemory) {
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
pub async fn restating_the_same_manager_is_not_a_change(store: &LogMemory) {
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
pub async fn a_merge_cannot_fold_a_bot_into_one_that_sits_below_it(store: &LogMemory) {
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

/// **Each edit, retraction and merge judges the chart inside its write.**
/// Only a managed bot's chain moves it; only the assistant adopts an unmanaged
/// leaf. Refused and permitted callers are paired, and cycles answer rather
/// than hanging.
pub async fn the_chart_is_judged_against_the_chain_read_inside_the_write(store: &LogMemory) {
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

/// **A merge into the caller's own bot cannot carry a ceiling onto it, and the
/// store decides that itself.** A caller-side check made before the merge
/// leaves a gap a second session of the same bot can write a ceiling into, so
/// the refusal has to come out of the merge. Nothing moves on a refusal. A
/// duplicate with no ceiling merges into the same bot, and the same duplicate
/// merges when somebody else is the caller, so the refusal cannot be a merge
/// that never runs.
pub async fn a_merge_into_the_callers_own_bot_cannot_carry_a_ceiling_onto_it(store: &LogMemory) {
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
pub async fn referring_to_finds_a_target_named_in_a_list_of_references(store: &LogMemory) {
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
pub async fn a_work_items_status_lands_whatever_word_it_holds(store: &LogMemory) {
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

pub async fn a_child_names_its_parent_and_reads_back(store: &LogMemory) {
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
pub async fn a_dated_series_under_one_parent_is_not_a_near_miss(store: &LogMemory) {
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
pub async fn a_numbered_series_under_one_parent_is_not_a_near_miss(store: &LogMemory) {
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

/// **Children come back as handles, one level down.** Zooming is the whole
/// point: a parent read hands back the branch names and nothing else, so
/// the caller pays only for the branch it descends into. A grandchild is
/// not a child, and a leaf has none.
pub async fn children_are_handles_and_one_level_deep(store: &LogMemory) {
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
pub async fn a_write_that_rewrites_a_child_leaves_it_where_it_was(store: &LogMemory) {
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
pub async fn a_parent_that_is_not_a_handle_is_refused_before_the_guard(store: &LogMemory) {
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
pub async fn children_of_an_unknown_entity_is_a_miss(store: &LogMemory) {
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
pub async fn an_unnamed_parent_is_refused_and_provisions_nothing(store: &LogMemory) {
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
pub async fn nothing_may_be_its_own_parent(store: &LogMemory) {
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

pub async fn prose_is_replaced_whole_and_reads_back(store: &LogMemory) {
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
pub async fn list_entities_filters_by_kind(store: &LogMemory) {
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
pub async fn update_entity_edits_metadata_in_place(store: &LogMemory) {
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
pub async fn update_entity_screens_a_colliding_rename(store: &LogMemory) {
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
pub async fn update_entity_does_not_re_screen_the_handle(store: &LogMemory) {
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
pub async fn a_creation_refused_on_the_name_alone_needs_a_reason_beside_the_token(
    store: &LogMemory,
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
pub async fn a_rename_and_a_relabel_refused_on_the_name_alone_need_a_reason_beside_the_token(
    store: &LogMemory,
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
pub async fn update_entity_screens_a_colliding_alias(store: &LogMemory) {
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
pub async fn update_entity_is_not_blocked_by_its_own_labels(store: &LogMemory) {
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
pub async fn update_entity_without_a_rename_is_not_screened(store: &LogMemory) {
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
pub async fn update_entity_unknown_handle_never_creates(store: &LogMemory) {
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
