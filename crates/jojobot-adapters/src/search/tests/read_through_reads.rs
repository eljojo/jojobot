//! **The memory half of the index reads the claims State through Reads**, so the
//! marks it keeps about what it could not read are driven by a State that cannot
//! answer (`blind_reads`).

use super::*;
use crate::testing::log_harness::LogHarness;
use jojobot_domain::memory::NewFact;

/// A log world holding one entity, Alpha, and the index over its State, filled. A write goes
/// through the harness's write handle, which publishes what it touches to the index.
async fn an_index_over_one_page() -> (LogHarness, Arc<IndexedMemory>) {
    let harness =
        LogHarness::boot(&jojobot_domain::memory::owned::Provisions::default(), &[]).await;
    harness
        .writes
        .add_entity(NewEntity::new(
            EntityId::person("person:alpha"),
            "Alpha",
            "user-named",
        ))
        .await
        .expect("adds")
        .written()
        .expect("lands");
    let store = Arc::new(
        IndexedMemory::over_reads_that_can_go_blind(harness.reads.clone(), harness.writer())
            .expect("index opens"),
    );
    store.rebuild().await.expect("the fill reads the State");
    (harness, store)
}

/// One row to write onto Alpha's page.
fn a_ferret() -> NewFact {
    build_new_fact(
        EntityId::person("person:alpha"),
        "keeps a ferret",
        date(2026, 1, 1),
    )
}

/// **A write the store took is not failed by the projection behind it.**
///
/// The re-index re-reads the doc AFTER the store has committed, so a transient
/// fault on that read must not fail the whole verb. A caller told nothing was
/// written tries again, and the fact is recorded twice. The store is the truth;
/// an index that could not refresh is a stale projection, not a failed write.
#[tokio::test]
async fn a_write_the_store_took_is_not_failed_by_a_refresh_that_could_not_run() {
    let (harness, store) = an_index_over_one_page().await;

    store.blind_reads(true);
    let written = harness
        .writes
        .capture(a_ferret())
        .await
        .expect("the store took the write, so the verb reports it");

    // The positive the whole case rests on: the write is reported, and it is the
    // write that was made. Asserting only that no error came back would pass on a
    // verb that returned an empty answer.
    let fact = written.written().expect("nothing blocks it");
    assert_eq!(fact.content, "keeps a ferret");
    let held = harness
        .reads
        .recall(&EntityId::person("person:alpha"))
        .expect("the claims read");
    assert_eq!(
        held.iter().map(|f| f.content.as_str()).collect::<Vec<_>>(),
        vec!["keeps a ferret"],
        "the row is on the page: the write committed and stayed committed"
    );
}

/// **A write the index could not read again makes the next search read the State or
/// refuse.** An answer without that write would read as "nothing says that". The positive it
/// rests on: once the State answers, the same search finds the write.
#[tokio::test]
async fn a_search_after_a_write_the_index_could_not_read_is_refused_until_it_can() {
    let (harness, store) = an_index_over_one_page().await;
    assert_eq!(store.memory_coverage_via_port(), Coverage::Loaded);

    store.blind_reads(true);
    harness
        .writes
        .capture(a_ferret())
        .await
        .expect("the store took the write");
    for query in ["ferret", "person:alpha"] {
        let answer = store.search_via_port(&SearchQuery::text(query)).await;
        assert!(answer.is_err(), "{query} was answered: {answer:?}");
    }
    assert_eq!(store.memory_coverage_via_port(), Coverage::Unread);

    store.blind_reads(false);
    let hits = store
        .search_via_port(&SearchQuery::text("ferret"))
        .await
        .expect("search ok");
    assert_eq!(hits.len(), 1, "the write is found: {hits:?}");
    assert_eq!(store.memory_coverage_via_port(), Coverage::Loaded);
}

/// **A boot fill that failed is made by the first search that can read the State**, and
/// until then a search is refused. A write taken in between does not stand for the fill: the
/// page nobody wrote to since is found by the same search.
#[tokio::test]
async fn a_boot_fill_that_never_ran_is_made_by_the_first_search_that_can() {
    // The store holds both pages before the server starts: nothing has been written
    // through the index.
    let harness =
        LogHarness::boot(&jojobot_domain::memory::owned::Provisions::default(), &[]).await;
    for (handle, name) in [("person:alpha", "Alpha"), ("person:beta", "Beta")] {
        harness
            .writes
            .add_entity(NewEntity::new(EntityId::person(handle), name, "user-named"))
            .await
            .expect("adds")
            .written()
            .expect("lands");
    }
    harness
        .writes
        .capture(build_new_fact(
            EntityId::person("person:beta"),
            "restrings the harp",
            date(2026, 1, 1),
        ))
        .await
        .expect("captures")
        .written()
        .expect("lands");
    // An index over the State that nothing has filled.
    let store = Arc::new(
        IndexedMemory::over_reads_that_can_go_blind(harness.reads.clone(), harness.writer())
            .expect("index opens"),
    );

    store.blind_reads(true);
    store
        .rebuild()
        .await
        .expect_err("the State cannot answer the fill");
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Unread,
        "nothing was read and nothing has been written"
    );

    store.blind_reads(false);
    harness
        .writes
        .capture(a_ferret())
        .await
        .expect("the store took the write");
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Unread,
        "one write taken in is not the fill"
    );
    for held in ["harp", "ferret"] {
        let hits = store
            .search_via_port(&SearchQuery::text(held))
            .await
            .expect("search ok");
        assert_eq!(hits.len(), 1, "{held}: {hits:?}");
    }
    assert_eq!(store.memory_coverage_via_port(), Coverage::Loaded);
}

/// **An index over a State that has not moved costs no re-read.** The boot fill reads the
/// corpus once; a search after it, with nothing written, asks the State for no listing. The
/// fill is the control: it builds a listing, so the counter observes the path.
#[tokio::test]
async fn an_unchanged_store_costs_no_re_read() {
    use jojobot_domain::log::claims::State;
    let (_harness, store) = an_index_over_one_page().await;

    State::reset_listings_examined();
    let hits = store
        .search_via_port(&SearchQuery::text("Alpha"))
        .await
        .expect("search answers");
    assert_eq!(hits.len(), 1, "the page is found");
    assert_eq!(
        State::listings_examined(),
        0,
        "the State did not move, so the search paid for no re-read"
    );

    store.rebuild().await.expect("the fill reads the State");
    assert!(
        State::listings_examined() > 0,
        "a fill builds a listing, so the counter observes the path"
    );
}

/// **A refresh on record as failed gets a real read on recovery**, though nothing was written
/// while the State was down: the State is exactly what it was, the case a skip that looked at
/// the State alone cannot tell from "still fine".
#[tokio::test]
async fn a_refresh_marked_failed_still_gets_a_real_read_on_recovery() {
    use jojobot_domain::log::claims::State;
    let (_harness, store) = an_index_over_one_page().await;

    store.blind_reads(true);
    crate::writer::publish::Subscriber::changed(
        store.as_ref(),
        &[crate::writer::publish::Change::Things {
            touched: vec![EntityId::person("person:alpha")],
            names_changed: false,
        }],
    )
    .await;
    store
        .search_via_port(&SearchQuery::text("Alpha"))
        .await
        .expect_err("a search the State cannot answer is refused");

    store.blind_reads(false);
    State::reset_listings_examined();
    store
        .search_via_port(&SearchQuery::text("Alpha"))
        .await
        .expect("search answers");
    assert!(
        State::listings_examined() > 0,
        "a refresh on record as failed must get a real attempt"
    );
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Loaded,
        "the real attempt succeeded, so the failure is cleared"
    );
}
