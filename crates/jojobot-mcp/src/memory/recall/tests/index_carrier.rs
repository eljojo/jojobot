//! A field-filtered recall over the real store and over what the build supplies, and a
//! browse that reads only what it serves.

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

/// The same case over the real store, with the same answers.
#[tokio::test]
async fn over_the_real_store_a_field_filtered_recall_answers_the_carriers() {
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
    a_field_filtered_recall_answers_the_carriers(
        writer.reads.clone(),
        writer.writes.clone(),
        writer.folded.writer(),
    )
    .await;
    store.stop().await;
}

/// **A key-filtered recall over what the build supplies still names it.** The
/// shipped views are records the store holds no row for, so the State has to answer
/// for them, or asking for the carriers of `selects` drops them from the answer. The handles come from the build's own provisions rather than from
/// this case, so a view added to the build is held to the same bar.
#[tokio::test]
async fn a_key_filtered_recall_over_the_shipped_views_names_every_one() {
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
            &crate::harness::handler_shipped()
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
    memory.reads = memory.reads.clone().with_subject_fault({
        let reads = reads.clone();
        move |name, _subject| {
            if name == "recall" {
                reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            Ok(())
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
