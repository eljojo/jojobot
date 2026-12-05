//! A field-filtered recall asks the search index for its carriers, trusts no cut or
//! stale answer, and reads only what it serves.

use super::*;

/// A scratch directory this test owns alone, removed when it is done —
/// the same shape `boundary`'s own fixture uses, local here because this
/// is the one case in this file needing a real store rather than the
/// fake.
struct LazinessScratch(std::path::PathBuf);

impl LazinessScratch {
    fn new() -> Self {
        let path = jojobot_adapters::testing::scratch_path("jojobot-mcp-recall-laziness");
        std::fs::create_dir_all(&path).expect("a scratch directory");
        LazinessScratch(path)
    }
}

impl Drop for LazinessScratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The same case over the real store: the answers are the same, and the index
/// is asked for the same keys and values.
#[tokio::test]
async fn over_the_real_store_a_field_filtered_recall_asks_the_index_and_answers_as_before() {
    let scratch = LazinessScratch::new();
    let mut store = jojobot_adapters::testing::start_unhurried(
        &scratch.0,
        jojobot_adapters::testing::free_port(),
    )
    .await
    .expect("the real store comes up");
    let pool = jojobot_adapters::testing::migrated_database(&store, "held")
        .await
        .expect("a database of this case's own");
    jojobot_adapters::dolt::migrate::run(&pool)
        .await
        .expect("the schema");
    let writer = jojobot_adapters::testing::TestStore::open(&pool).await;
    a_field_filtered_recall_asks_for_the_carriers(
        writer.reads.clone(),
        writer.writes.clone(),
        writer.folded.writer(),
    )
    .await;
    store.stop().await;
}

/// **A key-filtered recall over what the build supplies still names it.** The
/// shipped views are records the store holds no row for, so the index has to
/// hold them, or asking it for the carriers of `selects` drops them from the
/// answer. The handles come from the build's own provisions rather than from
/// this case, so a view added to the build is held to the same bar.
#[tokio::test]
async fn a_key_filtered_recall_over_the_shipped_views_names_every_one_through_the_index() {
    let supplied = crate::provisions();
    let shipped: Vec<String> = supplied
        .records()
        .filter(|(entity, fields)| {
            // A view that asks `overdue` selects no kind, so it holds no `selects`.
            entity.kind == EntityKind::VIEW && fields.contains_key("selects")
        })
        .map(|(entity, _)| entity.id.to_string())
        .collect();
    assert!(
        shipped.len() >= 2,
        "the build ships views to name: {shipped:?}"
    );
    for value in [None, Some("bot")] {
        let answer = json_of(
            &crate::harness::handler_shipped_indexed()
                .recall(Parameters(RecallArgs {
                    kind: Some("view".into()),
                    fields: Some(vec![KeyFilterArgs {
                        key: Some("selects".into()),
                        value: value.map(str::to_string),
                        compare: None,
                        scope: None,
                    }]),
                    ..of_nothing()
                }))
                .await
                .expect("recall ok"),
        );
        let named: Vec<&str> = answer["objects"]
            .as_array()
            .expect("objects")
            .iter()
            .filter_map(|o| o["id"].as_str())
            .collect();
        match value {
            None => {
                for handle in &shipped {
                    assert!(named.contains(&handle.as_str()), "{handle} in {answer}");
                }
            }
            Some(_) => assert!(named.contains(&"view:colleagues"), "{answer}"),
        }
    }
}

/// **A key-filtered recall does not trust an index answer cut at its ceiling.**
/// The candidates a filter gets from the index are a list of at most
/// `CARRIER_CANDIDATES_LIMIT`; at the ceiling the list may have lost carriers
/// the full read would find, so the full read stands. One short of the ceiling
/// the list is complete, and the walk reads those things and no others.
#[tokio::test]
async fn a_key_filtered_recall_falls_back_to_the_full_read_when_the_index_answer_is_cut() {
    let memory = shared_memory();
    let setup = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    let sid = writing_as(&setup);
    ensure(&setup, "thing:teapot").await;
    ensure(&setup, "thing:the-couch").await;
    capture_ok(
        &setup,
        CaptureArgs {
            sid: Some(sid),
            sets: Some([("volume".to_string(), "eleven".to_string())].into()),
            ..capture_args("thing:teapot", "the dial goes to eleven")
        },
    )
    .await;
    // The index names a thing that does not hold the key, and not the one that
    // does: a list that is complete would be believed, a cut one may not be.
    let the_couch = captured(&memory, "thing:the-couch").await;
    let hits = |count: usize| -> Vec<Hit> {
        std::iter::repeat_with(|| Hit::Entity {
            entity: the_couch.clone(),
            doc_id: "doc-couch".into(),
            edges: Vec::new(),
            answers: None,
        })
        .take(count)
        .collect()
    };
    let asked = || RecallArgs {
        kind: Some("thing".into()),
        fields: Some(vec![KeyFilterArgs {
            key: Some("volume".into()),
            value: Some("eleven".into()),
            compare: None,
            scope: None,
        }]),
        ..of_nothing()
    };
    let ids = |body: &serde_json::Value| -> Vec<String> {
        body["objects"]
            .as_array()
            .expect("objects")
            .iter()
            .map(|o| o["id"].as_str().expect("id").to_string())
            .collect()
    };

    let cut = handler_on(
        memory.clone(),
        Arc::new(SpySearch::answering(hits(CARRIER_CANDIDATES_LIMIT))),
    );
    let cut = recall_json(&cut, asked()).await;
    assert_eq!(ids(&cut), ["thing:teapot"], "{cut}");

    let whole = handler_on(
        memory,
        Arc::new(SpySearch::answering(hits(CARRIER_CANDIDATES_LIMIT - 1))),
    );
    let whole = recall_json(&whole, asked()).await;
    assert!(
        ids(&whole).is_empty(),
        "a list one short of the ceiling is the whole answer, and it names no carrier: {whole}"
    );
}

/// **A recall that asks the index for its candidates believes it only while the
/// memory half reads loaded.** An index that is behind the store may not hold a
/// carrier the store holds, and the read of everyone cannot miss one. The key
/// filter and the type question share the one guard.
///
/// The index here names a thing that does not carry the key and not the one that
/// does. Loaded, the walk believes it and finds nothing; in each of the three
/// states that read as behind, the carrier is found anyway.
#[tokio::test]
async fn a_recall_reads_everyone_when_the_index_is_behind_the_store() {
    use jojobot_domain::memory::search::{Behind, Coverage};

    let memory = shared_memory();
    let setup = handler_on(memory.clone(), Arc::new(SpySearch::default()));
    let sid = writing_as(&setup);
    setup
        .declare_type(Parameters(DeclareTypeArgs {
            must: None,
            request_id: None,
            override_token: None,
            override_reason: None,
            name: "loud".into(),
            fields: vec![FieldArgs {
                key: "volume".into(),
                holds: Some("text".into()),
                folds: None,
                required: false,
                one_of: None,
            }],
            sid: Some(sid.clone()),
        }))
        .await
        .expect("declare_type ok");
    ensure(&setup, "thing:teapot").await;
    ensure(&setup, "thing:the-couch").await;
    capture_ok(
        &setup,
        CaptureArgs {
            sid: Some(sid),
            sets: Some([("volume".to_string(), "eleven".to_string())].into()),
            ..capture_args("thing:teapot", "the dial goes to eleven")
        },
    )
    .await;
    let the_couch = captured(&memory, "thing:the-couch").await;
    let hits = vec![Hit::Entity {
        entity: the_couch,
        doc_id: "doc-couch".into(),
        edges: Vec::new(),
        answers: None,
    }];
    let by_key = || RecallArgs {
        kind: Some("thing".into()),
        fields: Some(vec![KeyFilterArgs {
            key: Some("volume".into()),
            value: Some("eleven".into()),
            compare: None,
            scope: None,
        }]),
        ..of_nothing()
    };
    let by_type = || RecallArgs {
        answers_type: Some("loud".into()),
        ..of_nothing()
    };
    let ids = |body: &serde_json::Value| -> Vec<String> {
        body["objects"]
            .as_array()
            .expect("objects")
            .iter()
            .map(|o| o["id"].as_str().expect("id").to_string())
            .collect()
    };

    for (coverage, believed) in [
        (Coverage::Loaded, true),
        (Coverage::Unread, false),
        (Coverage::Partial(Behind::Unscanned), false),
        (Coverage::Partial(Behind::Stale), false),
    ] {
        let reader = handler_on(
            memory.clone(),
            Arc::new(SpySearch::over_memory(coverage, hits.clone())),
        );
        for (asked, args) in [("key", by_key()), ("type", by_type())] {
            let body = recall_json(&reader, args).await;
            let found = ids(&body);
            // The type question reports whether its routed search hit the
            // ceiling. A search that was not believed routed nothing, so it
            // reports nothing rather than a cap of a list nobody used.
            if asked == "type" {
                assert_eq!(
                    body["candidates_capped"],
                    if believed {
                        serde_json::json!(false)
                    } else {
                        serde_json::Value::Null
                    },
                    "{coverage:?}: {body}"
                );
            }
            match believed {
                true => assert!(
                    found.is_empty(),
                    "{asked}: a loaded index is believed, and it names no carrier: {body}"
                ),
                false => assert_eq!(
                    found,
                    ["thing:teapot"],
                    "{asked}: an index that is behind ({coverage:?}) is not believed: {body}"
                ),
            }
        }
    }
}

/// **A browse that does not fit reads only the objects it serves, says exactly
/// how many it left out, and the offset it names reads the next part whole.**
/// Sixty places each hold a long record, so a part carries a few dozen of them
/// at most. The store is asked for the records of the objects served and the one
/// that overflowed, and not for the rest. Paired: the left-out count is the sixty
/// less the part, and reading on part by part serves every place once, in handle
/// order — so a read that dropped the count, or that skipped the objects it did
/// not read, fails.
#[tokio::test]
async fn a_browse_that_does_not_fit_reads_only_what_it_serves_and_counts_the_rest() {
    // Judge PORT: a_browse_that_does_not_fit_reads_only_what_it_serves_and_counts_the_rest.
    let mut memory = crate::harness::Served::plain();
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    memory.reads = memory.reads.clone().with_after_read({
        let reads = reads.clone();
        move |name| {
            if name == "recall" {
                reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            async {}
        }
    });
    let jojobot = crate::harness::handler_on(&memory);
    let handles: Vec<String> = (0..60)
        .map(|i| EntityId::new(EntityKind::PLACE, format!("browse-{i:02}")).to_string())
        .collect();
    for handle in &handles {
        let id = EntityId(handle.clone());
        // Staged past the near-miss screen, which would hold sixty numbered
        // names against each other; what is under test here is the read.
        memory.place_past_the_guard(&id).await;
        memory
            .writes
            .capture(NewFact {
                details: Some("a long account of the visit ".repeat(30)),
                ..NewFact::about(id, "was visited", jiff::civil::date(2026, 10, 1))
            })
            .await
            .expect("the record is written");
    }
    let browse = |offset: Option<u32>| RecallArgs {
        kind: Some("place".into()),
        facts: Some(true),
        offset,
        ..of_nothing()
    };

    let before = reads.load(std::sync::atomic::Ordering::SeqCst);
    let first = recall_json(&jojobot, browse(None)).await;
    let reads = reads.load(std::sync::atomic::Ordering::SeqCst) - before;
    let shown = first["objects"].as_array().expect("objects").len();
    assert!(
        reads >= shown,
        "the probe observed the served records: {shown} served, {reads} read"
    );
    assert!(
        shown > 1 && shown < 60,
        "the fixture must overflow the ceiling and still serve several: {shown}"
    );
    assert_eq!(
        first["not_shown"]["count"],
        60 - shown,
        "the left-out count is exactly what was not served: {first}"
    );
    assert!(
        reads <= shown + 3,
        "{shown} were served and {reads} were read; the rest of the sixty must not be"
    );

    // Reading on serves every place once, in handle order.
    let mut served: Vec<String> = first["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .map(|o| o["id"].as_str().expect("an id").to_string())
        .collect();
    let mut next = first["not_shown"]["offset"].as_u64();
    while let Some(offset) = next {
        let part = recall_json(&jojobot, browse(Some(offset as u32))).await;
        let objects = part["objects"].as_array().expect("objects");
        assert!(
            !objects.is_empty(),
            "a part that names a next one is not empty: {part}"
        );
        assert_eq!(
            objects[0]["id"].as_str(),
            Some(handles[served.len()].as_str()),
            "the part starts at the offset it was named by"
        );
        served.extend(
            objects
                .iter()
                .map(|o| o["id"].as_str().expect("an id").to_string()),
        );
        next = part["not_shown"]["offset"].as_u64();
    }
    assert_eq!(served, handles, "every place once, in handle order");
}
