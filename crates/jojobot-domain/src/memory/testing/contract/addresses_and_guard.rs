use super::base::{read_back, read_entity};
use super::structured_edges::assert_nothing_recorded;
use super::support::{add, capture, edit, other_caller, state};
use super::*;
use crate::memory::READ_FROM;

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

/// **An observation's content replacement must restate how the new words are
/// known.** Editing `content` with no `provenance` named would leave a system
/// named as the source of words it never held. A refusal makes the caller
/// decide: name provenance again, even to say it is known the same way as
/// before. An inference is not asked: its new words are an inference whoever
/// writes them (see `the_session_of_the_first_write_is_the_owner_of_testimony`).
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
    assert_eq!(read_back(store, &subject, &captured.id).await, captured);
}

/// **A settled claim reopens, and the store keeps it open.**
pub async fn a_reopened_claim_reads_back_open(store: &LogMemory) {
    let subject = EntityId::person("person:contract-reopening");
    let settled = capture(
        store,
        NewFact {
            provenance: Provenance::Testimony,
            ..NewFact::about(subject.clone(), "opens at seven", date(2026, 7, 1))
        },
    )
    .await;
    edit(
        store,
        &settled.address(),
        FactPatch {
            standing: Some(Standing::Open),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        read_back(store, &subject, &settled.id).await.standing,
        Standing::Open
    );
}

// --- the write guard, on the write path ----------------------------------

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

/// **The handle a caller must supply a record at**, before running a case
/// about a supplied record: a fixture that wired none there would pass on an
/// index nothing could ever miss (rule 234). The handle is the real shipped
/// view's, on the fictional roster already — the same one the review's
/// own example named.
pub const SUPPLIED_VIEW_FOR_THE_GUARD_SPECS: &str = "view:loops";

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
