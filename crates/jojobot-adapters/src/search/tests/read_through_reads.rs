//! **The memory half of the index reads the claims State through Reads**, so the
//! marks it keeps about what it could not read are driven by a State that cannot
//! answer (`blind_reads`).

use super::*;
use crate::testing::log_harness::LogHarness;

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
    NewFact::about(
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
        .await
        .expect("the claims read");
    assert_eq!(
        held.iter().map(|f| f.content.as_str()).collect::<Vec<_>>(),
        vec!["keeps a ferret"],
        "the row is on the page: the write committed and stayed committed"
    );
}

/// **An index that could not refresh says so, on every answer.**
///
/// Keeping the write and saying nothing would move the wrong answer from the
/// caller who wrote to every session that reads afterwards — and those have no
/// way to know. `search` is the only verb served from the index, so this is where
/// it has to be said.
#[tokio::test]
async fn a_doc_the_index_could_not_re_read_makes_the_memory_half_partial() {
    let (harness, store) = an_index_over_one_page().await;
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Loaded,
        "a scan that read the store holds all of it"
    );

    store.blind_reads(true);
    harness
        .writes
        .capture(a_ferret())
        .await
        .expect("the store took the write");

    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale),
        "the index holds the version before that write and has to say so"
    );
    assert_eq!(
        store.index().behind_now(),
        vec![EntityId::person("person:alpha")],
        "and it knows which document it is behind on"
    );
    // What `Partial` claims, and the half a bare "not Loaded" assertion would
    // miss: the hits that ARE there are real, and the new row is not among them.
    assert_eq!(
        store
            .search_via_port(&SearchQuery::text("person:alpha"))
            .await
            .expect("search ok")
            .len(),
        1,
        "the entity is still findable — partial is not empty"
    );
    assert!(
        store
            .search_via_port(&SearchQuery::text("ferret"))
            .await
            .expect("search ok")
            .is_empty(),
        "and the row the index could not read is the part that is missing"
    );
}

/// **A refresh that runs takes the mark off.** The state is "the index is behind
/// on this document", not "something went wrong once" — so the write that catches
/// it up clears it, and the answers stop hedging.
#[tokio::test]
async fn a_refresh_that_runs_clears_the_mark_and_the_hedge() {
    let (harness, store) = an_index_over_one_page().await;

    store.blind_reads(true);
    harness
        .writes
        .capture(a_ferret())
        .await
        .expect("the store took it");
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale)
    );

    store.blind_reads(false);
    harness
        .writes
        .capture(NewFact {
            content: "plays the sousaphone".into(),
            ..a_ferret()
        })
        .await
        .expect("the store took it");

    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Loaded,
        "the doc was re-read whole, so nothing on it is behind any more"
    );
    assert!(store.index().behind_now().is_empty());
    // The re-read is of the whole document, so the row written while the State
    // could not answer comes back with it.
    for missed in ["ferret", "sousaphone"] {
        assert_eq!(
            store
                .search_via_port(&SearchQuery::text(missed))
                .await
                .expect("search ok")
                .len(),
            1,
            "{missed} is findable once the refresh runs"
        );
    }
}

/// **The other way into `Partial`, and it takes away far more.**
///
/// A boot fill that never ran leaves the index holding nothing except what this
/// process has written since. A stale doc leaves it holding everything except one
/// write. Those are opposite claims about an empty result, and a caller decides
/// whether to believe one on exactly that difference — so `Partial` has to say
/// which state it is reporting. And the state does not last until a restart: the
/// next search makes the fill again.
#[tokio::test]
async fn a_boot_scan_that_never_ran_is_partial_for_the_other_reason() {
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
        .capture(NewFact::about(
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
        Coverage::Partial(Behind::Unscanned),
        "the fill never ran, so the index holds only the page this write touched"
    );
    assert!(
        store.index().behind_now().is_empty(),
        "and no document is behind: this write was re-read, which is the other state"
    );
    // Blind again to read the state itself: a search makes the fill again, so "the
    // fill never ran" is only observable while it still cannot run.
    store.blind_reads(true);
    assert_eq!(
        store
            .search_via_port(&SearchQuery::text("ferret"))
            .await
            .expect("search ok")
            .len(),
        1,
        "what this process wrote is indexed and findable"
    );
    assert!(
        store
            .search_via_port(&SearchQuery::text("harp"))
            .await
            .expect("search ok")
            .is_empty(),
        "and the page the fill never read is the part that is missing"
    );
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Unscanned),
        "the wider claim still wins: almost nothing is searchable"
    );

    // The first search that reaches the State fills the half that was never read.
    store.blind_reads(false);
    assert_eq!(
        store
            .search_via_port(&SearchQuery::text("harp"))
            .await
            .expect("search ok")
            .len(),
        1,
        "the page arrives on the first search that can reach the State"
    );
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Loaded,
        "…and the answer stops hedging, because the fill behind it ran"
    );
}

/// **A fill clears only what its own reading covered.**
///
/// A whole-corpus fill says "nothing is behind" on the strength of having read
/// everything. That is a claim about the State **as of the moment it read**: a
/// write can commit, fail its re-read and mark the index behind while the fill is
/// still in flight. Clearing the whole mark set on arrival then vouches for a write
/// the fill never saw, and `search` reports complete coverage over a document the
/// index does not hold — rule 130's shape, in the channel built to report exactly
/// this.
#[tokio::test]
async fn a_fill_in_flight_does_not_clear_a_mark_its_snapshot_predates() {
    let (harness, store) = an_index_over_one_page().await;
    assert_eq!(store.memory_coverage_via_port(), Coverage::Loaded);

    // A fill begins and takes its snapshot…
    let began = store.index().reading_begins();
    let snapshot = store.read_corpus().await.expect("the corpus reads");

    // …underneath it a write commits and its re-read cannot run…
    store.blind_reads(true);
    harness
        .writes
        .capture(a_ferret())
        .await
        .expect("the store took it");
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale),
        "the index says it is behind, which is the mark the fill must not clear"
    );

    // …and the fill's ingest lands with the snapshot it took before that write.
    store.blind_reads(false);
    store
        .index()
        .ingest_all(&snapshot, began, &Default::default())
        .expect("the ingest lands");

    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale),
        "a reading taken before the write cannot vouch for the write"
    );
}

/// **A fill in flight does not clear a corpus failure its snapshot predates** — the
/// sibling of the mark race above, on the flag rather than on the set.
#[tokio::test]
async fn a_fill_in_flight_does_not_clear_a_corpus_failure_it_predates() {
    let (_harness, store) = an_index_over_one_page().await;
    assert_eq!(store.memory_coverage_via_port(), Coverage::Loaded);

    let began = store.index().reading_begins();
    let snapshot = store.read_corpus().await.expect("the corpus reads");

    // A refresh of the whole corpus cannot reach the State.
    store.index().refresh_failed();
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale),
        "the index says it is behind the State, which is what must survive"
    );

    store
        .index()
        .ingest_all(&snapshot, began, &Default::default())
        .expect("the ingest lands");

    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale),
        "a reading taken before the failure cannot vouch for the State after it"
    );
}

/// **A vanished doc leaves no ghost.** Eviction has to key on the id the postings
/// were written under — the store's doc id — not the entity handle. It keyed on the
/// handle, so in the real store (where a doc id is the entity's own badge, not its
/// handle) the delete matched nothing: the entity was gone and every one of its hits
/// was still being served, forever, from the last scan.
#[tokio::test]
async fn reindexing_a_vanished_doc_evicts_every_hit_it_had() {
    let (_harness, store) = an_index_over_one_page().await;
    // A doc the State holds nothing for, under an id that is not its handle.
    let kenny = EntityId::person("person:kenny");
    store
        .index()
        .ingest_doc(
            &scan(
                "outline-uuid-kenny",
                Some(entity("person:kenny", "Kenny")),
                "Kenny is allergic to penicillin.",
                vec![fact(
                    "person:kenny",
                    "f1",
                    "keeps a ferret",
                    date(2026, 1, 1),
                )],
            ),
            &Default::default(),
        )
        .expect("the doc is indexed");
    for held in ["ferret", "penicillin"] {
        assert_eq!(
            store
                .search_via_port(&SearchQuery::text(held))
                .await
                .expect("search ok")
                .len(),
            1,
            "{held:?} is served while the doc is indexed"
        );
    }

    store.reindex(&kenny).await.expect("reindex ok");

    for gone in ["ferret", "penicillin"] {
        assert!(
            store
                .search_via_port(&SearchQuery::text(gone))
                .await
                .expect("search ok")
                .is_empty(),
            "{gone:?} must be gone from the index with its doc"
        );
    }
    assert!(
        store
            .search_via_port(&SearchQuery::text("person:kenny"))
            .await
            .expect("search ok")
            .is_empty(),
        "…and so must the entity, pin and all"
    );
    assert!(
        !store
            .search_via_port(&SearchQuery::text("person:alpha"))
            .await
            .expect("search ok")
            .is_empty(),
        "…while the entity whose page remains is still served"
    );
}

/// **The answer never claims to be complete after a fill that could not read the
/// State.** Rule 130: a wrong answer is a defect, and a wrong answer that vouches
/// for itself is worse. A change of unknown reach reaches a filled index, which
/// reads the corpus again and cannot: the answers still come (degrade, don't
/// error) and say they hold an older version, until a fill reads the State.
#[tokio::test]
async fn coverage_stops_claiming_loaded_when_a_fill_cannot_reach_the_state() {
    let (_harness, store) = an_index_over_one_page().await;
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Loaded,
        "a fill that just succeeded is complete coverage"
    );

    store.blind_reads(true);
    crate::writer::publish::Subscriber::changed(
        store.as_ref(),
        &[crate::writer::publish::Change::Things {
            touched: Vec::new(),
            names_changed: true,
            generation: None,
        }],
    )
    .await;

    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale),
        "the index could not read the State, so it holds an older version"
    );
    assert_eq!(
        store
            .search_via_port(&SearchQuery::text("person:alpha"))
            .await
            .expect("search ok")
            .len(),
        1,
        "degrade, don't error: the last good fill still answers"
    );

    store.blind_reads(false);
    assert_eq!(
        store
            .search_via_port(&SearchQuery::text("person:alpha"))
            .await
            .expect("search ok")
            .len(),
        1,
        "the entity is still there and still served"
    );
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Loaded,
        "the search that could reach the State made the fill, so the hedge is gone"
    );
}

/// **A search that owes the reader a reload re-reads the State, and says so when
/// it cannot.** A reload that failed leaves the reader on an older commit. The
/// next search makes the fill that puts it right; a fill that cannot read the
/// State marks the memory half stale, so the answer does not vouch for itself.
/// The debt is made through the mail half, so no memory mark is on record before
/// the search: only the refresh of the owing search can put one there.
#[tokio::test]
async fn a_search_that_owes_a_reload_marks_the_index_stale_when_its_fill_cannot_read_the_state() {
    let (_harness, store) = an_index_over_one_page().await;
    let index = store.index();
    index.fail_next_reload();
    index
        .ingest_mail(&[message("1", "pm", "dev", None, "body", MessageState::New)])
        .expect_err("the reload failed, so the ingest says so");
    assert!(index.owes_a_reload(), "the reader owes a reload");
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Loaded,
        "no memory mark is on record before the search"
    );

    store.blind_reads(true);
    store
        .search_via_port(&SearchQuery::text("person:alpha"))
        .await
        .expect("degrade, don't error");

    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale),
        "the fill the debt called for could not read the State"
    );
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
            touched: Vec::new(),
            names_changed: true,
            generation: None,
        }],
    )
    .await;
    assert_eq!(
        store.memory_coverage_via_port(),
        Coverage::Partial(Behind::Stale),
        "the State went down mid-refresh, so the index is behind"
    );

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

/// **A declaration forces a real read of the corpus**, with nothing else written since the
/// last one: two writes of a key read newest-only until the key is declared a counter, and
/// then the same two writes read as their sum.
#[tokio::test]
async fn a_declaration_forces_a_real_rescan() {
    use jojobot_domain::memory::types::{DeclaredType, Field};
    let (harness, store) = an_index_over_one_page().await;
    let alpha = EntityId::person("person:alpha");
    for (words, day) in [("lap one", 1), ("lap two", 2)] {
        harness
            .writes
            .capture(jojobot_domain::memory::testing::contract::state(NewFact {
                fields: [("laps".to_string(), "1".to_string())].into(),
                ..NewFact::about(alpha.clone(), words, date(2026, 9, day))
            }))
            .await
            .expect("capture ok")
            .written()
            .expect("not blocked");
    }
    let laps = |docs: &[DocScan]| {
        docs.iter()
            .find(|doc| doc.entity.as_ref().is_some_and(|entity| entity.id == alpha))
            .and_then(|doc| doc.fields.get("laps").cloned())
    };
    assert_eq!(
        laps(&store.read_corpus().await.expect("the corpus reads")).as_deref(),
        Some("1"),
        "undeclared, laps folds newest-write-wins: the second write alone"
    );

    harness
        .writes
        .declare_type(
            DeclaredType::new("running", vec![Field::summing("laps")]),
            None,
        )
        .await
        .expect("declare ok");
    assert_eq!(
        laps(&store.read_corpus().await.expect("the corpus reads")).as_deref(),
        Some("2"),
        "declared a counter, the same two writes now sum to two"
    );
}
