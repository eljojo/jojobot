use super::support::{add, capture, ensure, state};
use super::*;
use crate::testing::*;

// --- declared types ------------------------------------------------------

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
pub async fn a_graph_query_selects_a_kind_and_returns_its_prose(store: &LogMemory) {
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
pub async fn a_graph_query_filters_on_a_stored_value_and_walks_an_edge(store: &LogMemory) {
    let gathering = EntityId("event:contract-graph-gathering".into());
    let coming = EntityId::person("person:contract-graph-coming");
    let staying = EntityId::person("person:contract-graph-staying");
    ensure(store, &gathering).await;

    let yes = "yes = certain, ~confirmed~ 100% ünïcode";
    let reply = |who: &EntityId, answer: &str, said: &str| {
        state(
            build_new_fact(who.clone(), said, date(2026, 8, 10))
                .with_edge(Some(Edge::new(EdgeShape::Attendance, gathering.clone())))
                .with_fields(
                    [("answer".to_string(), answer.to_string())]
                        .into_iter()
                        .collect(),
                )
                .with_refs(Vec::new()),
        )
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
pub async fn a_documents_id_is_not_the_handle_and_survives_a_rewrite(store: &LogMemory) {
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
            build_entity_patch().with_name(Some("Contract Badged, renamed".into())),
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

/// **A relation walk reads what a thing holds now for a key a record sets, and
/// each record for a key a claim keeps as its own.** The holder sets a list of
/// two, then a later record sets one of them alone: the walk out reaches the one
/// it holds, the walk in to the dropped one reaches nothing, and the walk in to
/// the held one reaches the holder. A second holder keeps the same key as its
/// own field on two records, and nothing folds that, so the walk reaches both.
pub async fn a_relation_walk_reads_what_a_thing_holds_now(store: &LogMemory) {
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
            state(
                build_new_fact(holder.clone(), "what the holder needs", date(2026, 8, day))
                    .with_fields(needs(value)),
            ),
        )
        .await;
    }
    for (value, day) in [(dropped.to_string(), 10), (held.to_string(), 11)] {
        capture(
            store,
            build_new_fact(own.clone(), "what this record names", date(2026, 8, day))
                .with_fields(needs(value)),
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
pub async fn a_handle_under_an_undeclared_key_follows_a_rename(store: &LogMemory) {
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
        state(
            build_new_fact(
                holder.clone(),
                "waits on the work before it moves",
                date(2026, 8, 1),
            )
            .with_fields(
                [
                    ("blocks".to_string(), was.to_string()),
                    ("waits_on".to_string(), format!("{was}, {other}")),
                    ("note".to_string(), format!("held up by {was} today")),
                ]
                .into_iter()
                .collect(),
            ),
        ),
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
pub async fn a_thing_reads_back_as_its_fields_folded(store: &LogMemory) {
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
            state(
                build_new_fact(subject.clone(), "a sitting at the bench", date(2026, 4, 18))
                    .with_fields(
                        fields
                            .iter()
                            .map(|(key, value)| (key.to_string(), value.to_string()))
                            .collect(),
                    ),
            ),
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

/// **A refused declaration declares nothing.** A type with no keys is refused,
/// and the list of declared types reads as it did.
/// Sabotage: let a declaration with no keys pass the shape check.
pub async fn a_refused_declaration_declares_nothing(store: &LogMemory) {
    let before = store.declared_types();
    let refused = store
        .declare_type(DeclaredType::new("contract-keyless", Vec::new()), None)
        .await;
    assert!(
        matches!(refused, Err(MemoryError::InvalidType(_))),
        "{refused:?}"
    );
    assert_eq!(store.declared_types(), before);
}
