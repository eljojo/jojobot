use super::base::{read_back, read_entity};
use super::structured_edges::assert_nothing_recorded;
use super::support::{add, capture, edit, ensure, other_caller, state};
use super::*;
use crate::memory::{READ_FROM, Receipt};

// --- addresses and update ------------------------------------------------

/// Every fact read back carries its global address, and that address is
/// exactly what `update_fact` accepts — the pairing that makes facts
/// editable at all.
pub async fn facts_carry_a_usable_address(store: &LogMemory) {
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
pub async fn update_fact_edits_in_place(store: &LogMemory) {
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
async fn writes_of_claim(store: &LogMemory, address: &FactAddress) -> usize {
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
pub async fn an_edit_against_a_stale_revision_is_refused_and_writes_nothing(store: &LogMemory) {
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
pub async fn a_text_edit_lands_on_the_text_it_read_and_is_refused_when_the_claim_moved(
    store: &LogMemory,
) {
    use super::super::super::text_edit::{TextEdit, TextField};
    async fn read_text_edit(
        store: &LogMemory,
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

/// Write `text` as the claim's details, against the revision it was read at.
async fn edit_with(store: &LogMemory, address: &FactAddress, text: String, revision: usize) {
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
pub async fn an_edit_can_carry_a_new_day_and_omitted_leaves_it_alone(store: &LogMemory) {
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
pub async fn a_refutation_is_an_ordinary_content_edit(store: &LogMemory) {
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
pub async fn promotion_to_testimony_needs_confirmation(store: &LogMemory) {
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
pub async fn a_content_replacement_without_provenance_is_refused(store: &LogMemory) {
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
pub async fn a_hedged_claim_round_trips(store: &LogMemory) {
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
pub async fn standing_defaults_to_what_the_provenance_implies(store: &LogMemory) {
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
pub async fn a_capture_declares_its_own_standing(store: &LogMemory) {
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
pub async fn settling_a_hedge_needs_confirmation_and_keeps_its_provenance(store: &LogMemory) {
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
pub async fn reopening_a_settled_claim_needs_no_ceremony(store: &LogMemory) {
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
pub async fn a_patch_moves_only_the_axis_it_names(store: &LogMemory) {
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
pub async fn demotion_to_inference_is_free(store: &LogMemory) {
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
pub async fn update_fact_unknown_address_never_creates(store: &LogMemory) {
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
pub async fn update_fact_tells_an_unknown_handle_from_an_empty_entity(store: &LogMemory) {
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

// --- the write guard, on the write path ----------------------------------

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
pub async fn add_entity_guards_hold_for_stored_and_supplied(
    stored: &LogMemory,
    supplied: &LogMemory,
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

async fn add_entity_guards_hold_for<B: support::Backing>(store: &LogMemory, backing: &B) {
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
pub async fn an_existing_thing_appears_in_its_kinds_listing_stored_and_supplied(
    stored: &LogMemory,
    supplied: &LogMemory,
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
async fn an_existing_thing_is_in_its_kinds_listing<B: support::Backing>(
    store: &LogMemory,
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
pub async fn capture_requires_an_existing_subject(store: &LogMemory) {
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
pub async fn capture_requires_an_existing_edge_object(store: &LogMemory) {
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
pub async fn update_fact_requires_an_existing_edge_object(store: &LogMemory) {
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
pub async fn a_rename_and_a_recreated_handle_does_not_hijack_an_edge(store: &LogMemory) {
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
pub async fn a_rename_and_a_recreated_handle_does_not_hijack_a_ref(store: &LogMemory) {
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
pub async fn a_rename_and_a_recreated_handle_does_not_hijack_a_parent(store: &LogMemory) {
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
pub async fn a_same_handle_rename_with_a_different_parent_reparents(store: &LogMemory) {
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
pub async fn a_same_handle_rename_naming_no_real_change_is_still_refused(store: &LogMemory) {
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
pub async fn a_same_handle_rename_naming_an_unknown_parent_is_blocked(store: &LogMemory) {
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
pub async fn add_entity_keeps_its_alternate_names(store: &LogMemory) {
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
pub async fn add_entity_screens_every_name_an_entity_answers_to(store: &LogMemory) {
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
pub async fn a_stored_row_at_a_supplied_handle_is_named_and_left_alone(store: &LogMemory) {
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

    let held = store
        .list_entities(None)
        .await
        .expect("finding the stored rows under a supplied handle is not a refusal");
    let named = crate::memory::owned::stored_rows_under_supplied_handles(&held, &supplied);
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
pub async fn a_claim_on_a_supplied_record_reads_back(store: &LogMemory) {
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
pub async fn a_claim_on_a_supplied_record_is_in_its_one_document(served: &LogMemory) {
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
pub async fn every_entity_read_answers_for_a_supplied_record(store: &LogMemory) {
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
pub async fn a_captured_claim_reads_through_every_gated_read_stored_and_supplied(
    stored: &LogMemory,
    supplied: &LogMemory,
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
async fn a_captured_claim_reads_through_every_gated_read<B: support::Backing>(
    store: &LogMemory,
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
pub async fn an_edit_on_a_captured_claim_lands_stored_and_supplied(
    stored: &LogMemory,
    supplied: &LogMemory,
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

async fn an_edit_on_a_captured_claim_lands<B: support::Backing>(store: &LogMemory, backing: &B) {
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
pub async fn a_retraction_on_a_captured_claim_lands_stored_and_supplied(
    stored: &LogMemory,
    supplied: &LogMemory,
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

async fn a_retraction_on_a_captured_claim_lands<B: support::Backing>(
    store: &LogMemory,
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
pub async fn a_rename_of_a_supplied_handle_is_refused_not_a_silent_no_op(store: &LogMemory) {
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
pub async fn an_entity_history_returns_each_earlier_value_in_order_naming_its_session(
    store: &LogMemory,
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
pub async fn a_merge_is_in_the_history_of_the_survivor_and_of_the_children_it_moved(
    store: &LogMemory,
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
pub async fn archive_entity_persists_the_reason_and_the_moment(store: &LogMemory) {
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
pub async fn a_second_archive_is_refused_not_overwritten(store: &LogMemory) {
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
pub async fn an_archive_of_a_supplied_handle_is_refused_not_a_silent_no_op(store: &LogMemory) {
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
pub async fn a_merge_naming_a_supplied_handle_is_refused_not_a_silent_no_op(store: &LogMemory) {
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
pub async fn a_second_rename_of_a_stale_handle_reports_where_it_went(store: &LogMemory) {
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
pub async fn malformed_entity_fields_are_rejected(store: &LogMemory) {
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
pub async fn a_cross_link_takes_the_task_layers_own_grammar(store: &LogMemory) {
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
pub async fn a_field_at_the_validators_limit_survives_storage(store: &LogMemory) {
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
