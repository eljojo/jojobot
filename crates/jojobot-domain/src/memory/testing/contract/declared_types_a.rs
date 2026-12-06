use super::base::{read_back, thing_fields};
use super::support::{add, capture, edit, ensure, other_caller, state, state_patch};
use super::*;

// --- declared types ------------------------------------------------------

/// Declare a type the store is expected to keep.
async fn declare(store: &LogMemory, declared: DeclaredType) -> DeclaredType {
    let name = declared.name.clone();
    store
        .declare_type(declared, None)
        .await
        .unwrap_or_else(|e| panic!("declaring '{name}' should succeed: {e}"))
}

/// One type out of the store's own listing.
async fn read_type(store: &LogMemory, name: &str) -> DeclaredType {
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
pub async fn a_declared_type_reads_back(store: &LogMemory) {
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
pub async fn the_type_roster_is_ordered_by_name(store: &LogMemory) {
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
pub async fn declaring_a_type_again_replaces_its_keys(store: &LogMemory) {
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
pub async fn a_type_with_no_keys_is_refused_and_writes_nothing(store: &LogMemory) {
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

/// **A type that ships with the software is closed to callers, and the
/// store is what closes it.**
///
/// Three claims in one case, because each is worthless without the others.
/// The origin survives being written and read back — a store that dropped
/// it would leave every shipped type looking like a caller's. A caller's
/// declaration over that name is refused and changes nothing. And the same
/// caller's own type still replaces on redeclare, so what was refused is
/// the origin and not the act of redeclaring.
pub async fn a_shipped_type_refuses_a_callers_redeclaration(store: &LogMemory) {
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
pub async fn a_shipped_write_displacing_a_callers_type_is_remembered(store: &LogMemory) {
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
pub async fn a_shipped_type_declared_fresh_displaces_nothing(store: &LogMemory) {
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
pub async fn two_stored_types_may_name_one_key(store: &LogMemory) {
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
pub async fn a_stored_type_matches_a_record_that_never_declared_it(store: &LogMemory) {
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
pub async fn a_value_is_found_without_naming_the_key_it_is_under(store: &LogMemory) {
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
pub async fn an_edit_serves_refs_under_the_handles_they_answer_to(store: &LogMemory) {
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
pub async fn a_rewrite_can_take_the_edge_off_and_leaves_it_alone_otherwise(store: &LogMemory) {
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
pub async fn a_walk_marks_a_link_whose_claim_the_store_took_back(store: &LogMemory) {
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
pub async fn a_types_must_refuses_a_claim_that_does_not_meet_it(store: &LogMemory) {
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
pub async fn a_must_token_lifts_only_the_rule_it_names(store: &LogMemory) {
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
pub async fn a_must_relative_day_counts_from_the_callers_day(store: &LogMemory) {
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
pub async fn a_stored_must_refuses_no_write_while_it_is_switched_off(store: &LogMemory) {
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

pub async fn a_trip_records_who_came_and_answers_from_either_end(store: &LogMemory) {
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
async fn walked_from(
    store: &LogMemory,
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

pub async fn a_declared_reference_key_is_walkable_against_the_store(store: &LogMemory) {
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
pub async fn a_reference_keeps_the_kind_it_points_at(store: &LogMemory) {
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
pub async fn a_reference_must_name_an_entity_that_exists(store: &LogMemory) {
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
pub async fn a_field_naming_nothing_is_refused_under_any_key(store: &LogMemory) {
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

/// **An archived entity can be restored, and restoring moves nothing else.**
///
/// Archiving touches only the entity's own state: its claims, its edges and its
/// children stand as recorded. Restoring clears that state and says what it
/// cleared, and the entity is back in the default listing. Each half alone
/// passes on a store nobody wants: a restore that forgets the archive reason
/// leaves the history unwritable, and one that touched the claims or children
/// would be undoing more than was done.
pub async fn an_archived_entity_is_restored_and_nothing_else_moves(store: &LogMemory) {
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
pub async fn a_walk_flags_a_link_drawn_by_a_claim_archived_through_an_ordinary_edit(
    store: &LogMemory,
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
/// the prepare case `a_capture_is_held_to_its_subjects_kind`, which holds the
/// other half. Delete the fit guard outright and this one still passes —
/// "no write is refused" is exactly what a build with no guard does. Only
/// the kind half can tell the two apart.
///
/// A contract case rather than a domain one: what is under test is that a
/// STORE takes the write and the key is gone afterwards, which only a store
/// can answer for.
pub async fn a_declared_type_with_no_must_governs_no_write(store: &LogMemory) {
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
async fn kept_by(
    store: &LogMemory,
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
pub async fn a_filter_tree_gives_the_same_answer_from_every_store(store: &LogMemory) {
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
pub async fn the_newest_write_wins_however_old_the_record_it_landed_in(store: &LogMemory) {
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
pub async fn a_deadline_on_a_claim_about_a_person_does_not_make_the_person_owed(store: &LogMemory) {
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
pub async fn a_cleared_key_is_not_resurrected_by_an_older_record(store: &LogMemory) {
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
pub async fn clearing_a_key_the_record_never_carried_changes_nothing(store: &LogMemory) {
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
pub async fn a_long_history_is_cut_to_its_newest_and_says_how_many(store: &LogMemory) {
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
pub async fn a_read_of_facts_says_how_many_times_each_was_written(store: &LogMemory) {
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
pub async fn a_walk_with_no_facts_carries_no_revision_counts(store: &LogMemory) {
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

/// 🚨 **The batched read of a whole entity's history agrees with the
/// per-record read, fact for fact.**
///
/// One entity holding a claim nobody corrected and one corrected once —
/// the same pairing the per-fact case above uses, so a build that only
/// gets the single-write case right cannot pass both.
pub async fn claim_histories_agrees_with_claim_history_per_fact(store: &LogMemory) {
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
pub async fn a_pet_is_its_own_kind_in_the_store(store: &LogMemory) {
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
